//! Calls between Go and C (design/05-cgo-abi.md). Oracle: runtime/cgocall.go, the assembly
//! functions asmcgocall and cgocallback, runtime/cgo/gcc_*.c, and needm and dropm of proc.go.
//!
//! C functions run on the stack of the thread, and their goroutine is in a system call: the
//! scheduler may take its processor away, and a collection looks at the Go part of its stack.

use crate::asm::*;
use crate::lock::{futexsleep, futexwakeup, lock, unlock};
use crate::proc;
use crate::runtime2::*;
use std::ptr::{addr_of, addr_of_mut, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::*};

pub type CFunc = unsafe extern "C" fn(*mut libc::c_void) -> i32;

/// Set when the runtime of a program that uses cgo can run Go code; a futex.
static READY: AtomicU32 = AtomicU32::new(0);

pub fn enabled() -> bool {
    READY.load(Relaxed) != 0
}
/// Called before the initialisation of packages.
#[no_mangle]
pub unsafe extern "C" fn rt_cgo_init(extra_m_in_use: *const AtomicU32) {
    EXTRA_IN_USE = extra_m_in_use;
    crate::signal::init_cgo();
    libc::pthread_key_create(addr_of_mut!(KEY), Some(thread_exit));
    READY.store(1, Release);
    futexwakeup(&READY, i32::MAX);
}

/// Behind rt_cgocall, which has pushed `saved` and noted the registers in the G.
pub unsafe extern "C" fn cgocall(f: CFunc, arg: *mut libc::c_void, saved: *const Saved) -> i32 {
    let mp = (*getg()).m;
    (*mp).ncgo += 1;
    proc::reentersyscall((*saved).pc, saved as usize, (*saved).rbp);
    // Not taken before: whoever looks at it must also see that there is a system call.
    (*mp).incgo = true;
    let r = rt_asmcgocall(f, arg);
    (*mp).incgo = false;
    (*mp).ncgo -= 1;
    proc::rt_exitsyscall();
    r
}

/// A call from C to Go, on the stack of the goroutine, in case a panic leaves it for good.
#[repr(C)]
pub struct Callback {
    pub outer: *mut Callback,
    /// The stack pointer of g0 before the call to C, see rt_cgocallback.
    g0_sp: usize,
    ncgo: i32,
}
impl Callback {
    /// Oracle: unwindm.
    pub unsafe fn unwind(&self) {
        let mp = (*getg()).m;
        (*(*mp).g0).sched.sp = self.g0_sp;
        (*mp).ncgo = self.ncgo - 1;
        Callback::unlock_thread(mp);
        (*getg()).callback = self.outer;
    }
    unsafe fn unlock_thread(mp: *mut M) {
        (*mp).locked_int -= 1;
        if (*mp).locked_int == 0 && (*mp).locked_ext == 0 {
            proc::rt_lock_thread(false);
        }
    }
}

/// Calls the Go function `f`, which was made by cgo for an exported function.
#[no_mangle]
pub unsafe extern "C" fn crosscall2(f: CFunc, frame: *mut libc::c_void, _size: i32, _context: usize) {
    let foreign = getg().is_null();
    if foreign {
        needm();
    }
    let mp = (*getg()).m;
    if getg() != (*mp).g0 || !(*mp).isextra && !(*mp).incgo {
        crate::fatal("runtime: call from C to Go outside of a call from Go to C");
    }
    let (g0, here) = ((*mp).g0, &raw const foreign as usize);
    if here < (*g0).stack.lo || here >= (*g0).stack.hi {
        // C code has switched to a stack of its own, whose size is not known.
        (*g0).stackguard0 = 0;
    }
    rt_cgocallback(f, frame, (*mp).isextra && (*mp).ncgo == 0);
    if foreign {
        bindm();
    }
}

/// The part of cgocallback on the stack of the goroutine. Oracle: cgocallbackg.
pub unsafe extern "C" fn callbackg(f: CFunc, frame: *mut libc::c_void, foreign: bool) {
    let gp = getg();
    let mp = (*gp).m;
    let saved = ((*gp).syscallpc, (*gp).syscallsp, (*gp).syscallbp, (*gp).syscallregs);
    // rt_cgocallback has pushed the old one.
    let g0_sp = *((*(*mp).g0).sched.sp as *const usize);
    let mut c = Callback { outer: (*gp).callback, g0_sp, ncgo: (*mp).ncgo };
    (*gp).callback = &raw mut c;
    let was_in_c = std::mem::replace(&mut (*mp).incgo, false);
    // The goroutine must not leave the thread, where C code expects the callback to return.
    (*mp).locked_int += 1;
    proc::rt_lock_thread(true);
    proc::rt_exitsyscall();
    proc::init_random(mp);

    (crate::program().hooks.cgocallback)(f, frame, foreign);

    Callback::unlock_thread(mp);
    (*gp).callback = c.outer;
    (*gp).syscallregs = saved.3;
    proc::reentersyscall(saved.0, saved.1, saved.2);
    (*mp).incgo = was_in_c;
}

// ---- threads created by C

/// Ms that are not in use, with their goroutines, linked by `schedlink`.
static mut EXTRA: *mut M = null_mut();
static EXTRA_LOCK: Mutex = Mutex::new();
/// extraMInUse of overlay/runtime.
static mut EXTRA_IN_USE: *const AtomicU32 = std::ptr::null();
/// Its value is the M that is bound to a thread.
static mut KEY: libc::pthread_key_t = 0;

/// The number of Ms for threads of C code.
pub fn extra_ms() -> i32 {
    EXTRA_MS.load(Relaxed)
}
static EXTRA_MS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Gives the current thread, which the runtime does not know, an M with a goroutine that looks as if
/// it had called C.
unsafe fn needm() {
    let mut mask = std::mem::zeroed();
    let mut all = std::mem::zeroed();
    libc::sigfillset(&mut all);
    libc::pthread_sigmask(libc::SIG_SETMASK, &all, &mut mask);
    lock(&EXTRA_LOCK);
    let mut mp = EXTRA;
    if !mp.is_null() {
        EXTRA = (*mp).schedlink;
    }
    unlock(&EXTRA_LOCK);
    if mp.is_null() {
        mp = proc::new_extra_m();
        EXTRA_MS.fetch_add(1, Relaxed);
    }
    (*mp).schedlink = null_mut();
    (*mp).sigmask = mask;
    proc::set_g0_stack(mp);
    // What is above belongs to C.
    (*(*mp).g0).sched.sp = 0;
    setg((*mp).g0);
    proc::minit(mp);
    proc::casgstatus((*mp).curg, Gdeadextra, Gsyscall);
    proc::sched().ngsys.fetch_sub(1, SeqCst);
    (*EXTRA_IN_USE).fetch_add(1, SeqCst);
}
/// Keeps the M for the next callback, until the thread ends. Oracle: cgoBindM.
unsafe fn bindm() {
    if libc::pthread_getspecific(*addr_of!(KEY)).is_null() {
        libc::pthread_setspecific(*addr_of!(KEY), (*getg()).m.cast());
    }
}
/// Oracle: dropm.
unsafe extern "C" fn thread_exit(mp: *mut libc::c_void) {
    let mp: *mut M = mp.cast();
    proc::casgstatus((*mp).curg, Gsyscall, Gdeadextra);
    proc::sched().ngsys.fetch_add(1, SeqCst);
    (*EXTRA_IN_USE).fetch_sub(1, SeqCst);
    let mut mask = std::mem::zeroed();
    let mut all = std::mem::zeroed();
    libc::sigfillset(&mut all);
    libc::pthread_sigmask(libc::SIG_SETMASK, &all, &mut mask);
    proc::unminit(mp);
    setg(null_mut());
    lock(&EXTRA_LOCK);
    (*mp).schedlink = EXTRA;
    EXTRA = mp;
    unlock(&EXTRA_LOCK);
    libc::pthread_sigmask(libc::SIG_SETMASK, &mask, null_mut());
}

/// Called first by exported functions, possibly by a constructor of a library. The result is
/// for crosscall2 and `_cgo_release_context`: there is no context without SetCgoTraceback.
#[no_mangle]
pub unsafe extern "C" fn _cgo_wait_runtime_init_done() -> usize {
    while READY.load(Acquire) == 0 {
        futexsleep(&READY, 0, -1);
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
