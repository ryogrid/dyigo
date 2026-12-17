//! The dyigo runtime (design/04-runtime.md): a port of the scheduler of the official runtime, and what its
//! allocator and collector, which are compiled from Go, need of the system.
//!
//! Conventions: `rt_*` functions are called by generated code and by the Go part
//! of the runtime, overlay/runtime. Go pointers must never be stored in Rust heap
//! memory, which the collector does not scan.
//!
//! `rt_*` functions run on the stack of the goroutine. They are not preempted and need not check the
//! stack (see stack.rs), but must not block for long other than by `proc::rt_gopark` or in a system
//! call as the scheduler knows it.
#![allow(clippy::missing_safety_doc, clippy::not_unsafe_ptr_arg_deref)]
#![allow(non_upper_case_globals)]

pub mod aes;
pub mod asm;
pub mod bytealg;
pub mod cgo;
pub mod chacha8;
pub mod crc32;
pub mod gc;
pub mod cpuprof;
pub mod getrandom;
pub mod memmove;
pub mod goasm;
pub mod iface;
pub mod level;
pub mod lock;
pub mod netpoll;
pub mod os;
pub mod panic;
pub mod print;
pub mod proc;
pub mod runtime2;
pub mod sha;
pub mod signal;
pub mod stack;
pub mod strings;
pub mod symtab;
pub mod types;

use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::*};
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
    /// The processor that the code needs, see level.rs.
    pub level: usize,
    pub hooks: Hooks,
}
/// Go functions called by this library, in the order of HOOKS in
/// crates/lower/src/link.rs. They are defined in overlay/runtime.
#[repr(C)]
pub struct Hooks {
    pub main: extern "C" fn(*const Code) -> !,
    pub error: extern "C" fn(i64, *const u8, usize) -> !,
    pub fatal_panic: extern "C" fn(*mut panic::Panic) -> !,
    pub sigpanic: extern "C" fn(u32, usize, usize, usize) -> !,
    /// Calls the function of a new goroutine.
    pub goexit: extern "C" fn(*const Code),
    /// (*timers).check(now): returns the time, when the next timer expires and whether any ran.
    pub check_timers: extern "C" fn(*mut u8, i64, *mut i64, *mut u64) -> i64,
    /// Moves timers from the second to the first.
    pub take_timers: extern "C" fn(*mut u8, *mut u8),
    /// The goroutine changes between two statuses, and other activity starts (1) or ends (-1).
    pub bubble_status: extern "C" fn(*mut u8, *mut G, u32, u32),
    pub bubble_active: extern "C" fn(*mut u8, i64),
    pub cgocallback: extern "C" fn(cgo::CFunc, *mut libc::c_void, bool),
    // See overlay/runtime/proc_gc_dyigo.go.
    pub schedinit: extern "C" fn(i32, *const *const u8) -> i32,
    pub minit: extern "C" fn(*mut M),
    pub proc_init: extern "C" fn(*mut P, i32),
    pub proc_destroy: extern "C" fn(*mut P),
    pub procs_resized: extern "C" fn(i32, i32, i64),
    pub acquirep: extern "C" fn(*mut P),
    pub proc_idle: extern "C" fn(*mut P, i64, bool),
    pub find_gc_worker: extern "C" fn(*mut P, i64) -> *mut G,
    pub assign_gc_worker: extern "C" fn(*mut P, i64) -> bool,
    pub release_next_worker: extern "C" fn(*mut P),
    pub should_schedule_worker: extern "C" fn(*mut P) -> bool,
    pub need_idle_worker: extern "C" fn() -> bool,
    pub idle_worker: extern "C" fn(*mut P) -> *mut G,
    pub wake_finalizers: extern "C" fn(),
    pub sysmon: extern "C" fn(i64) -> bool,
    pub goroutine_ends: extern "C" fn(*mut G),
    pub add_scannable: extern "C" fn(*mut P, i64),
    /// A goroutine was runnable for this time before it ran.
    pub time_to_run: extern "C" fn(i64),
    pub wb_flush: extern "C" fn(),
    /// Contention of a lock of the runtime that the current M released, and storing it (mLockProfile).
    pub record_unlock: extern "C" fn(i64),
    pub store_lock_profile: extern "C" fn(),
}
use runtime2::{G, M, P};
#[repr(C)]
pub struct Root {
    pub ptr: *const u8,
    pub size: usize,
    pub n: usize,
    /// Which words of each of the n elements contain pointers.
    pub mask: *const u8,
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
    os::checkfds();
    let level = (*p).level as u8;
    if !level::has(level) {
        let (n, more) = if level == level::ZEN3 { (3, " and AES, PCLMULQDQ, VAES, VPCLMULQDQ, SHA and ADX instructions (Zen 3 or later)") } else { (level, "") };
        write_stderr(format!("This program can only be run on AMD64 processors with v{n} microarchitecture support{more}.\n").as_bytes());
        libc::_exit(1);
    }
    asm::WIDE.store(level >= 3, Relaxed);
    gc::init();
    stack::init();
    signal::init();
    proc::run_main()
}

/// See debug.SetCrashOutput; all ones for none.
static CRASH_FD: AtomicUsize = AtomicUsize::new(usize::MAX);
/// The goroutine that reports a crash.
static CRASHING: AtomicPtr<runtime2::G> = AtomicPtr::new(std::ptr::null_mut());

#[no_mangle]
pub extern "C" fn rt_crash_fd(fd: usize) -> usize {
    CRASH_FD.swap(fd, SeqCst)
}
/// Lets only the first thread that reports a fatal error go on; others wait for it to end the program, as with gc
/// (startpanic_m). The same thread may go on, to report an error while it reports one.
pub fn first_fatal() {
    static THREAD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
    let me = unsafe { libc::gettid() };
    match THREAD.compare_exchange(0, me, SeqCst, SeqCst) {
        Ok(_) => {}
        Err(t) if t == me => {}
        Err(_) => loop {
            unsafe { libc::pause() };
        },
    }
}
#[no_mangle]
pub extern "C" fn rt_crashing() {
    CRASHING.store(asm::getg(), SeqCst);
    CRASHED.store(true, SeqCst);
}
static CRASHED: AtomicBool = AtomicBool::new(false);
/// Is the program ending because of an error?
pub fn crashing() -> bool {
    CRASHED.load(SeqCst)
}

pub unsafe fn write_stderr(b: &[u8]) {
    write_all(2, b);
    let g = CRASHING.load(Relaxed);
    if !g.is_null() && g == asm::getg() && CRASH_FD.load(SeqCst) != usize::MAX {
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
