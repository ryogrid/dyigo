//! Calls between Go and C (design/05-cgo-abi.md). Oracle: runtime/cgocall.go, the assembly
//! functions asmcgocall and cgocallback, runtime/cgo/gcc_*.c.
//!
//! C functions run on the stack of the goroutine. While they do, its stack pointer and
//! registers are published, as for a parked goroutine: the collector scans the Go part of the
//! stack and does not interrupt system calls of C code with signals.

use crate::sched::{self, getg, Status};
use std::sync::atomic::{AtomicU32, Ordering::*};

pub type CFunc = unsafe extern "C" fn(*mut libc::c_void) -> i32;

/// Set when the runtime of a program that uses cgo can run Go code; a futex.
static READY: AtomicU32 = AtomicU32::new(0);

pub fn enabled() -> bool {
    READY.load(Relaxed) != 0
}
/// Called before the initialisation of packages.
#[no_mangle]
pub unsafe extern "C" fn rt_cgo_init() {
    crate::signal::init_cgo();
    READY.store(1, Release);
    sched::futex_wake(&READY, i32::MAX);
}

// The collector must see the registers that functions of C save only in their own frames.
std::arch::global_asm!(
    ".globl rt_cgocall", ".type rt_cgocall,@function",
    "rt_cgocall:",
    "push rbp", "mov rbp, rsp", "push rbx", "push r12", "push r13", "push r14", "push r15", "sub rsp, 8",
    "mov rdx, rsp", "call {f}",
    "add rsp, 8", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp", "ret",
    f = sym cgocall,
);
unsafe extern "C" fn cgocall(f: CFunc, arg: *mut libc::c_void, sp: usize) -> i32 {
    let g = getg();
    set_status(g, Status::Foreign, sp);
    let r = f(arg);
    // Waits for the end of a collection.
    set_status(g, Status::Running, 0);
    r
}
unsafe fn set_status(g: *mut sched::G, s: Status, sp: usize) {
    sched::lock();
    (*g).status = s;
    (*g).sp = sp;
    sched::unlock();
}

/// A call from C to Go, for the walk over its stack: C code need not keep frame
/// pointers. On the stack of `crosscall2`.
pub struct Callback {
    /// Published by the call to C that it is part of, or 0.
    pub sp: usize,
    pub outer: *mut Callback,
}

/// Calls the Go function `f`, which was made by cgo for an exported function.
#[no_mangle]
pub unsafe extern "C" fn crosscall2(f: CFunc, frame: *mut libc::c_void, _size: i32, _context: usize) {
    let callback = crate::program().hooks.cgocallback;
    let g = getg();
    if g.is_null() {
        let state = sched::adopt();
        let mut c = Callback { sp: 0, outer: std::ptr::null_mut() };
        (*state.0).callback = &raw mut c;
        callback(f, frame, true);
        return sched::abandon(state);
    }
    if (*g).status != Status::Foreign {
        crate::fatal("runtime: call from C to Go outside of a call from Go to C");
    }
    let sp = (*g).sp;
    set_status(g, Status::Running, 0);
    let mut c = Callback { sp, outer: (*g).callback };
    (*g).callback = &raw mut c;
    // A panic may leave this frame for good.
    callback(f, frame, false);
    (*g).callback = c.outer;
    set_status(g, Status::Foreign, sp);
}

/// Called first by exported functions, possibly by a constructor of a library. The result is
/// for crosscall2 and `_cgo_release_context`: there is no context without SetCgoTraceback.
#[no_mangle]
pub unsafe extern "C" fn _cgo_wait_runtime_init_done() -> usize {
    while READY.load(Acquire) == 0 {
        sched::futex_wait(&READY, 0);
    }
    0
}
#[no_mangle]
pub extern "C" fn _cgo_release_context(_context: usize) {}

/// The wrappers made by cgo compare two results of this to find out whether a callback has moved
/// the stack, which never happens.
#[no_mangle]
pub extern "C" fn _cgo_topofstack() -> *const u8 {
    std::ptr::null()
}

/// Functions that package syscall uses in programs with cgo, because libc applies them to all
/// threads. Oracle: runtime/cgo/linux_syscall.c.
#[repr(C)]
pub struct ArgSet {
    args: *const usize,
    result: usize,
}
macro_rules! libc_calls {
    ($($name:ident = $f:ident($($i:literal),*);)*) => {$(
        #[no_mangle]
        pub unsafe extern "C" fn $name(x: *mut ArgSet) {
            let r = libc::$f($(*(*x).args.add($i) as _),*);
            (*x).result = if r == -1 { *libc::__errno_location() as usize } else { r as usize };
        }
    )*};
}
libc_calls! {
    _cgo_libc_setegid = setegid(0);
    _cgo_libc_seteuid = seteuid(0);
    _cgo_libc_setgid = setgid(0);
    _cgo_libc_setgroups = setgroups(0, 1);
    _cgo_libc_setregid = setregid(0, 1);
    _cgo_libc_setresgid = setresgid(0, 1, 2);
    _cgo_libc_setresuid = setresuid(0, 1, 2);
    _cgo_libc_setreuid = setreuid(0, 1);
    _cgo_libc_setuid = setuid(0);
}
