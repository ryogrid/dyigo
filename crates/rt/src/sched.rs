//! Goroutines as kernel threads, the runtime lock, parking, and stopping the world.

use crate::panic::{DeferFrame, Panic};
use std::cell::Cell;
use std::ptr::{addr_of, addr_of_mut, null_mut};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

const STACK_SIZE: usize = 256 << 20;
const STOP_SIGNAL: i32 = libc::SIGURG;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Created, thread not yet running Go code.
    Starting,
    Running,
    /// Blocked under the runtime lock with `sp` published.
    Parked,
}

pub struct G {
    pub id: u64,
    pub next: *mut G,
    prev: *mut G,
    pub status: Status,
    pub sp: usize,
    pub stack_hi: usize,
    pub stack_lo: usize,
    pub context: *mut libc::ucontext_t,
    thread: libc::pthread_t,
    start: *const extern "C" fn(),
    wake: AtomicU32,
    pub frame: *mut DeferFrame,
    pub panics: *mut Panic,
    /// Handshake of `recover`, see panic.rs.
    pub armed: bool,
    pub callee: *const u8,
}

thread_local!(static CURRENT: Cell<*mut G> = const { Cell::new(null_mut()) });

pub fn getg() -> *mut G {
    CURRENT.get()
}

// ---- the runtime lock: protects the heap, channels and the list of Gs

static LOCK: AtomicU32 = AtomicU32::new(0);

unsafe fn futex_wait(a: &AtomicU32, v: u32) {
    libc::syscall(libc::SYS_futex, a.as_ptr(), libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG, v, 0usize);
}
unsafe fn futex_wake(a: &AtomicU32, n: i32) {
    libc::syscall(libc::SYS_futex, a.as_ptr(), libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG, n);
}

pub unsafe fn lock() {
    if LOCK.compare_exchange(0, 1, Acquire, Relaxed).is_ok() {
        return;
    }
    for _ in 0..100 {
        std::hint::spin_loop();
        if LOCK.load(Relaxed) == 0 && LOCK.compare_exchange(0, 1, Acquire, Relaxed).is_ok() {
            return;
        }
    }
    while LOCK.swap(2, Acquire) != 0 {
        futex_wait(&LOCK, 2);
    }
}
pub unsafe fn unlock() {
    if LOCK.swap(0, Release) == 2 {
        futex_wake(&LOCK, 1);
    }
}

// ---- all goroutines

static mut ALL: *mut G = null_mut();
static mut NEXT_ID: u64 = 1;
/// Goroutines that are not parked.
static mut RUNNING: usize = 0;

pub unsafe fn first_g() -> *mut G {
    ALL
}

unsafe fn spawn(start: *const extern "C" fn()) {
    let g = Box::into_raw(Box::new(G {
        id: 0, next: null_mut(), prev: null_mut(), status: Status::Starting, sp: 0, stack_hi: 0, stack_lo: 0,
        context: null_mut(), thread: 0, start: std::ptr::null(), wake: AtomicU32::new(0), frame: null_mut(), panics: null_mut(),
        armed: false, callee: std::ptr::null(),
    }));
    lock();
    // Only now: until it is in the list, the collector does not see `g`.
    (*g).start = start;
    (*g).id = NEXT_ID;
    NEXT_ID += 1;
    (*g).next = ALL;
    if !ALL.is_null() {
        (*ALL).prev = g;
    }
    ALL = g;
    RUNNING += 1;
    unlock();
    // `start` is now reachable through the list.
    let mut attr = std::mem::zeroed();
    libc::pthread_attr_init(&mut attr);
    libc::pthread_attr_setstacksize(&mut attr, STACK_SIZE);
    libc::pthread_attr_setdetachstate(&mut attr, libc::PTHREAD_CREATE_DETACHED);
    let mut t = 0;
    let mut tries = 0;
    while libc::pthread_create(&mut t, &attr, thread_main, g.cast()) != 0 {
        tries += 1;
        if tries > 1000 {
            crate::fatal("runtime: failed to create new OS thread");
        }
        libc::usleep(1000);
    }
    libc::pthread_attr_destroy(&mut attr);
}

extern "C" fn thread_main(arg: *mut libc::c_void) -> *mut libc::c_void {
    unsafe {
        let g: *mut G = arg.cast();
        CURRENT.set(g);
        let mut attr = std::mem::zeroed();
        libc::pthread_getattr_np(libc::pthread_self(), &mut attr);
        let (mut lo, mut size) = (null_mut(), 0);
        libc::pthread_attr_getstack(&attr, &mut lo, &mut size);
        libc::pthread_attr_destroy(&mut attr);
        // Signals are handled on a separate stack so that overflow can be reported.
        const ALT: usize = 64 << 10;
        let alt = libc::mmap(null_mut(), ALT, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
        let ss = libc::stack_t { ss_sp: alt, ss_flags: 0, ss_size: ALT };
        libc::sigaltstack(&ss, null_mut());

        lock();
        (*g).thread = libc::pthread_self();
        (*g).stack_lo = lo as usize;
        (*g).stack_hi = lo as usize + size;
        (*g).status = Status::Running;
        unlock();

        let start = (*g).start;
        crate::panic::call_closure(start);
        finish()
    }
}

/// Ends the current goroutine.
pub unsafe fn finish() -> ! {
    let g = getg();
    lock();
    if (*g).prev.is_null() {
        ALL = (*g).next;
    } else {
        (*(*g).prev).next = (*g).next;
    }
    if !(*g).next.is_null() {
        (*(*g).next).prev = (*g).prev;
    }
    RUNNING -= 1;
    check_deadlock();
    unlock();
    // From here on no stop signal is sent to this thread.
    let mut old: libc::stack_t = std::mem::zeroed();
    let off = libc::stack_t { ss_sp: null_mut(), ss_flags: libc::SS_DISABLE, ss_size: 0 };
    libc::sigaltstack(&off, &mut old);
    libc::munmap(old.ss_sp, old.ss_size);
    CURRENT.set(null_mut());
    drop(Box::from_raw(g));
    libc::pthread_exit(null_mut())
}

unsafe fn check_deadlock() {
    if RUNNING == 0 {
        // There are no timers or pollers in generation 1 yet.
        if ALL.is_null() || MAIN_EXITED {
            crate::fatal("no goroutines (main called runtime.Goexit) - deadlock!");
        }
        crate::fatal("all goroutines are asleep - deadlock!");
    }
}
static mut MAIN_EXITED: bool = false;

#[no_mangle]
pub unsafe extern "C" fn rt_go(closure: *const extern "C" fn()) {
    if closure.is_null() {
        crate::fatal("go of nil func value");
    }
    spawn(closure);
}

extern "C" fn main_start() {
    unsafe {
        ((*crate::PROGRAM).main)();
        libc::_exit(0)
    }
}

pub unsafe fn run_main() -> ! {
    let mut sa: libc::sigaction = std::mem::zeroed();
    sa.sa_sigaction = stop_handler as *const () as usize;
    sa.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART | libc::SA_ONSTACK;
    libc::sigfillset(&mut sa.sa_mask);
    libc::sigaction(STOP_SIGNAL, &sa, null_mut());
    static MAIN: extern "C" fn() = main_start;
    spawn(addr_of!(MAIN));
    loop {
        libc::pause();
    }
}

// ---- parking

/// Blocks the current goroutine until `ready`. Called with the lock held;
/// returns without it.
pub unsafe fn park() {
    crate::gc::rt_with_regs(park_at);
}
unsafe extern "C" fn park_at(sp: usize) {
    let g = getg();
    (*g).sp = sp;
    (*g).status = Status::Parked;
    (*g).wake.store(0, Relaxed);
    RUNNING -= 1;
    check_deadlock();
    unlock();
    while (*g).wake.load(Acquire) == 0 {
        futex_wait(&(*g).wake, 0);
    }
}
/// Makes a parked goroutine runnable. Called with the lock held, so it cannot
/// happen during a collection.
pub unsafe fn ready(g: *mut G) {
    (*g).status = Status::Running;
    (*g).sp = 0;
    RUNNING += 1;
    (*g).wake.store(1, Release);
    futex_wake(&(*g).wake, 1);
}

// ---- stopping the world (with the lock held)

static STOPPED: AtomicUsize = AtomicUsize::new(0);
static EPOCH: AtomicU32 = AtomicU32::new(0);

extern "C" fn stop_handler(_: i32, _: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    unsafe {
        let errno = *libc::__errno_location();
        let g = getg();
        if !g.is_null() {
            let uc: *mut libc::ucontext_t = uc.cast();
            (*g).sp = (*uc).uc_mcontext.gregs[libc::REG_RSP as usize] as usize;
            (*g).context = uc;
            let e = EPOCH.load(Acquire);
            STOPPED.fetch_add(1, AcqRel);
            while EPOCH.load(Acquire) == e {
                futex_wait(&EPOCH, e);
            }
            STOPPED.fetch_sub(1, AcqRel);
        }
        *libc::__errno_location() = errno;
    }
}

pub unsafe fn stop_world() {
    let me = getg();
    // Stragglers of the previous collection must have left the handler.
    while STOPPED.load(Acquire) != 0 {
        libc::sched_yield();
    }
    let (mut n, mut g) = (0, ALL);
    while !g.is_null() {
        if g != me && (*g).status == Status::Running {
            n += 1;
            libc::pthread_kill((*g).thread, STOP_SIGNAL);
        }
        g = (*g).next;
    }
    while STOPPED.load(Acquire) != n {
        libc::sched_yield();
    }
}

pub unsafe fn start_world() {
    let mut g = *addr_of_mut!(ALL);
    while !g.is_null() {
        if (*g).status == Status::Running {
            (*g).sp = 0;
            (*g).context = null_mut();
        }
        g = (*g).next;
    }
    EPOCH.fetch_add(1, AcqRel);
    futex_wake(&EPOCH, i32::MAX);
}
