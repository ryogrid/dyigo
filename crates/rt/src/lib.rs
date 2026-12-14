//! The dyigo runtime, generation 1 (design/04-runtime.md): one kernel thread per
//! goroutine and a stop-the-world mark and sweep collector.
//!
//! Conventions: `rt_*` functions are called by generated code and by the Go part
//! of the runtime, overlay/runtime. Go pointers must never be stored in Rust heap
//! memory, which the collector does not scan.
#![allow(clippy::missing_safety_doc, clippy::not_unsafe_ptr_arg_deref)]
#![allow(non_upper_case_globals)]

pub mod bubble;
pub mod bytealg;
pub mod cgo;
pub mod chan;
pub mod gc;
pub mod iface;
pub mod os;
pub mod panic;
pub mod print;
pub mod sched;
pub mod sema;
pub mod signal;
pub mod strings;
pub mod symtab;
pub mod timer;
pub mod types;

use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::*};
use types::{Str, Type};

/// The code of a Go function. They all take the closure context in r10, which
/// functions without captures ignore.
pub type Code = *const u8;

/// What the compiler tells the runtime about the program (crates/emit/src/lib.rs).
#[repr(C)]
pub struct Program {
    /// Func value that initialises all packages and calls main.main.
    pub start: *const Code,
    pub roots: *const Root,
    pub nroots: usize,
    pub itabs: *const u8,
    pub nitabs: usize,
    pub typelinks: *const u8,
    pub ntypelinks: usize,
    pub hooks: Hooks,
}
/// Go functions called by this library, in the order of HOOKS in
/// crates/lower/src/link.rs. They are defined in overlay/runtime.
#[repr(C)]
pub struct Hooks {
    pub main: extern "C" fn(i32, *const *const u8, *const Code) -> !,
    pub error: extern "C" fn(i64, *const u8, usize) -> !,
    pub fatal_panic: extern "C" fn(*mut panic::Panic) -> !,
    pub sigpanic: extern "C" fn(u32, usize, usize, usize) -> !,
    /// Calls the function of a new goroutine.
    pub goexit: extern "C" fn(*const Code),
    pub clear_pools: extern "C" fn(),
    pub timers: Code,
    pub run_timer: extern "C" fn(*mut timer::Timer, usize, i64),
    pub cgocallback: extern "C" fn(cgo::CFunc, *mut libc::c_void, bool),
}
#[repr(C)]
pub struct Root {
    pub ptr: *const u8,
    pub size: usize,
}

static mut PROGRAM: *const Program = std::ptr::null();
static mut ARGS: (i32, *const *const u8) = (0, std::ptr::null());

pub fn program() -> &'static Program {
    unsafe { &*PROGRAM }
}

#[no_mangle]
pub unsafe extern "C" fn rt_start(p: *const Program, argc: i32, argv: *const *const u8) -> ! {
    PROGRAM = p;
    ARGS = (argc, argv);
    gc::init();
    signal::init();
    sched::run_main()
}

/// See debug.SetCrashOutput; all ones for none.
static CRASH_FD: AtomicUsize = AtomicUsize::new(usize::MAX);
/// The goroutine that reports a crash.
static CRASHING: AtomicPtr<sched::G> = AtomicPtr::new(std::ptr::null_mut());

#[no_mangle]
pub extern "C" fn rt_crash_fd(fd: usize) -> usize {
    CRASH_FD.swap(fd, SeqCst)
}
#[no_mangle]
pub extern "C" fn rt_crashing() {
    CRASHING.store(sched::getg(), SeqCst);
}

pub unsafe fn write_stderr(b: &[u8]) {
    write_all(2, b);
    let g = CRASHING.load(Relaxed);
    if !g.is_null() && g == sched::getg() && CRASH_FD.load(SeqCst) != usize::MAX {
        write_all(CRASH_FD.load(SeqCst) as i32, b);
    }
}
unsafe fn write_all(fd: i32, mut b: &[u8]) {
    while !b.is_empty() {
        let n = libc::write(fd, b.as_ptr().cast(), b.len());
        if n < 0 {
            if *libc::__errno_location() == libc::EINTR {
                continue;
            }
            return;
        }
        b = &b[n as usize..];
    }
}

pub use symtab::fatal;

/// Raises errorString(msg).
pub unsafe fn runtime_error(msg: &str) -> ! {
    (program().hooks.error)(0, msg.as_ptr(), msg.len())
}
/// Raises plainError(msg).
pub unsafe fn plain_error(msg: &str) -> ! {
    (program().hooks.error)(1, msg.as_ptr(), msg.len())
}
pub unsafe fn uncomparable(t: *const Type) -> ! {
    (program().hooks.error)(2, t.cast(), 0)
}
pub unsafe fn nil_dereference() -> ! {
    (program().hooks.error)(3, std::ptr::null(), 0)
}

pub(crate) unsafe fn bytes<'a>(s: Str) -> &'a [u8] {
    if s.len == 0 { &[] } else { std::slice::from_raw_parts(s.ptr, s.len as usize) }
}
