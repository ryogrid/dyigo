//! Goroutines as kernel threads, the runtime lock, parking, and stopping the world.

use crate::bubble::{self, Bubble};
use crate::panic::{DeferFrame, Panic};
use crate::symtab::fatal_all;
use crate::types::Pair;
use crate::Code;
use std::cell::Cell;
use std::ptr::{addr_of, addr_of_mut, null_mut};
use std::sync::atomic::{compiler_fence, AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering::*};

const STACK_SIZE: usize = 256 << 20;
pub const STOP_SIGNAL: i32 = libc::SIGURG;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Created, thread not yet running Go code.
    Starting,
    Running,
    /// Blocked under the runtime lock with `sp` published.
    Parked,
    /// In a C function, also with `sp` published, see cgo.rs.
    Foreign,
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
    tid: i32,
    /// Waiting for the runtime lock, or about to.
    locking: AtomicBool,
    /// Made ready, but its thread has not continued yet.
    resuming: AtomicBool,
    /// Stack pointer in `rt_thread_run`.
    base: usize,
    pub start: *const Code,
    /// Belongs to the thread, which looks at it also between two goroutines.
    wake: &'static AtomicU32,
    /// The Go part of the state, struct g in overlay/runtime/runtime2.go.
    pub go: *mut u8,
    /// Does not count as a goroutine of the program.
    pub system: bool,
    /// Runs on a thread that was created by C code.
    pub adopted: bool,
    /// Holds processor `pin - 1`, see `rt_proc_pin`.
    pin: usize,
    pins: u32,
    /// Depth of print statements.
    pub printing: u32,
    deadline: i64,
    /// Why it is parked, and since when, if a collection has seen it so.
    pub reason: &'static str,
    pub since: i64,
    /// The goroutine that created it and the return address of the go statement.
    pub parent: u64,
    pub go_pc: usize,
    /// Calls of LockOSThread minus those of UnlockOSThread: if not 0, the thread ends with the
    /// goroutine, since it may have state of its own.
    pub locked: u32,
    /// Signal, code, address and pc of the fault that raised the current panic.
    pub signal: [usize; 4],
    /// The innermost call from C on this stack.
    pub callback: *mut crate::cgo::Callback,
    pub frame: *mut DeferFrame,
    pub panics: *mut Panic,
    /// Handshake of `recover`, see panic.rs.
    pub armed: bool,
    pub callee: *const u8,
    /// The bubble of testing/synctest that it belongs to, or null.
    pub bubble: *mut Bubble,
    /// Parked so that only goroutines of the bubble can wake it.
    idle: bool,
    /// In `uninterrupted`, and whether it was to stop meanwhile. Shared with the signal handler.
    busy: Cell<bool>,
    stop: Cell<bool>,
    pub cache: crate::gc::Cache,
}

impl G {
    fn new(wake: &'static AtomicU32) -> G {
        G {
            id: 0, next: null_mut(), prev: null_mut(), status: Status::Starting, sp: 0, stack_hi: 0, stack_lo: 0, context: null_mut(), thread: 0, tid: 0, locking: AtomicBool::new(false), resuming: AtomicBool::new(false), base: 0,
            start: std::ptr::null(), reason: "", since: 0, parent: 0, go_pc: 0, signal: [0; 4], wake, go: null_mut(), system: false, adopted: false, callback: null_mut(), pin: 0, pins: 0, printing: 0, deadline: 0,
            frame: null_mut(), panics: null_mut(), armed: false, callee: std::ptr::null(), locked: 0, bubble: null_mut(), idle: false,
            busy: Cell::new(false), stop: Cell::new(false), cache: crate::gc::Cache::new(),
        }
    }
}

thread_local!(static CURRENT: Cell<*mut G> = const { Cell::new(null_mut()) });

pub fn getg() -> *mut G {
    CURRENT.get()
}

// ---- the runtime lock: protects the heap, channels and the list of Gs

static LOCK: AtomicU32 = AtomicU32::new(0);

pub unsafe fn futex_wait(a: &AtomicU32, v: u32) {
    libc::syscall(libc::SYS_futex, a.as_ptr(), libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG, v, 0usize);
}
/// At most `ns` nanoseconds.
unsafe fn futex_wait_for(a: &AtomicU32, v: u32, ns: i64) {
    let t = libc::timespec { tv_sec: ns / 1_000_000_000, tv_nsec: ns % 1_000_000_000 };
    libc::syscall(libc::SYS_futex, a.as_ptr(), libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG, v, &t);
}
pub unsafe fn futex_wake(a: &AtomicU32, n: i32) {
    libc::syscall(libc::SYS_futex, a.as_ptr(), libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG, n);
}
/// Wakes one thread. Nothing happens if the memory does not exist any more.
unsafe fn futex_wake_address(a: *const u32) {
    libc::syscall(libc::SYS_futex, a, libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG, 1);
}

static OWNER: AtomicPtr<G> = AtomicPtr::new(null_mut());

pub unsafe fn lock() {
    if LOCK.compare_exchange(0, 1, Acquire, Relaxed).is_err() {
        lock_slow();
    }
    OWNER.store(getg(), Relaxed);
}
#[cold]
unsafe fn lock_slow() {
    for _ in 0..100 {
        std::hint::spin_loop();
        if LOCK.load(Relaxed) == 0 && LOCK.compare_exchange(0, 1, Acquire, Relaxed).is_ok() {
            return;
        }
    }
    let g = getg();
    if !g.is_null() {
        (*g).locking.store(true, SeqCst);
    }
    while LOCK.swap(2, Acquire) != 0 {
        futex_wait(&LOCK, 2);
    }
    if !g.is_null() {
        (*g).locking.store(false, SeqCst);
    }
}
pub unsafe fn unlock() {
    OWNER.store(null_mut(), Relaxed);
    // Copied, since it belongs to others as soon as the lock is free.
    let (n, woken) = (NWOKEN, WOKEN);
    NWOKEN = 0;
    if LOCK.swap(0, Release) == 2 {
        futex_wake(&LOCK, 1);
    }
    for g in &woken[..n] {
        futex_wake_address(*g);
    }
}

/// Wake words of threads to be woken by `unlock`: not while holding the lock, for which they
/// often wait next.
static mut WOKEN: [*const u32; MAX_WOKEN] = [std::ptr::null(); MAX_WOKEN];
const MAX_WOKEN: usize = 8;
static mut NWOKEN: usize = 0;

// Values of `G::wake`.
const WAIT: u32 = 0;
const GO: u32 = 1;
/// Sleeping in the kernel.
const ASLEEP: u32 = 2;

/// Lets the thread of a goroutine continue. The lock is held.
unsafe fn wake(g: *mut G) {
    if (*g).wake.swap(GO, Release) == ASLEEP {
        if NWOKEN < MAX_WOKEN {
            WOKEN[NWOKEN] = (*g).wake.as_ptr();
            NWOKEN += 1;
        } else {
            futex_wake((*g).wake, 1);
        }
    }
}
/// Does the current thread hold the lock?
pub fn lock_held() -> bool {
    !getg().is_null() && OWNER.load(Relaxed) == getg()
}

/// A mutex of Go code: 0 free, 1 locked, 2 locked with waiters.
#[no_mangle]
pub unsafe extern "C" fn rt_mutex_lock(a: &AtomicU32) {
    if a.compare_exchange(0, 1, Acquire, Relaxed).is_err() {
        while a.swap(2, Acquire) != 0 {
            futex_wait(a, 2);
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_mutex_unlock(a: &AtomicU32) {
    if a.swap(0, Release) == 2 {
        futex_wake(a, 1);
    }
}

// ---- all goroutines

static mut ALL: *mut G = null_mut();
static mut NEXT_ID: u64 = 1;
/// Goroutines that are neither parked nor sleeping.
static mut RUNNING: usize = 0;
static mut SLEEPING: usize = 0;
/// Goroutines of the program, and all threads.
static mut USER: usize = 0;
static mut THREADS: usize = 0;

pub unsafe fn first_g() -> *mut G {
    ALL
}

impl G {
    unsafe fn free(g: *mut G) {
        drop(Box::from_raw((*g).wake.as_ptr().cast::<AtomicU32>()));
        drop(Box::from_raw(g));
    }
    /// Adds it to the list of all goroutines. The lock is held.
    unsafe fn link(&mut self) {
        self.id = NEXT_ID;
        NEXT_ID += 1;
        self.next = ALL;
        if !ALL.is_null() {
            (*ALL).prev = self;
        }
        ALL = self;
        THREADS += 1;
        USER += !self.system as usize;
        let running = self.status != Status::Parked;
        RUNNING += running as usize;
        let creator = getg();
        if !self.system && !creator.is_null() && !(*creator).bubble.is_null() {
            self.bubble = (*creator).bubble;
            self.idle = !running;
            bubble::count(self.bubble, 1, running as i64);
        }
    }
    /// The reverse, for a running goroutine.
    unsafe fn unlink(&mut self) {
        if self.prev.is_null() {
            ALL = self.next;
        } else {
            (*self.prev).next = self.next;
        }
        if !self.next.is_null() {
            (*self.next).prev = self.prev;
        }
        self.cache.flush();
        RUNNING -= 1;
        if !self.bubble.is_null() {
            bubble::ended(self);
        }
        THREADS -= 1;
        USER -= !self.system as usize;
    }
    /// Records the current thread and its stack.
    unsafe fn set_thread(&mut self) {
        let mut attr = std::mem::zeroed();
        libc::pthread_getattr_np(libc::pthread_self(), &mut attr);
        let (mut lo, mut size) = (null_mut(), 0);
        libc::pthread_attr_getstack(&attr, &mut lo, &mut size);
        libc::pthread_attr_destroy(&mut attr);
        self.thread = libc::pthread_self();
        self.tid = libc::gettid();
        self.stack_lo = lo as usize;
        self.stack_hi = lo as usize + size;
        crate::asm::set_guard(self.stack_lo + SLACK);
    }
}

/// Below the stack guard, for code that does not look at it.
const SLACK: usize = 256 << 10;

/// Called if the stack pointer, less the size of a frame, is below the guard.
pub unsafe extern "C" fn newstack(frame: usize, sp: usize) {
    let g = getg();
    if sp - frame < (*g).stack_lo + SLACK {
        crate::asm::set_guard(0);
        let (lo, hi) = ((*g).stack_lo, (*g).stack_hi);
        let text = format!("runtime: goroutine stack exceeds 1000000000-byte limit\nruntime: sp={sp:#x} stack=[{lo:#x}, {hi:#x}]\n");
        crate::write_stderr(text.as_bytes());
        crate::fatal("stack overflow");
    }
}

const ALT_STACK: usize = 1 << 20;

/// Signals are handled on a separate stack so that overflow can be reported
/// and printed with a traceback.
unsafe fn alt_stack() {
    let p = libc::mmap(null_mut(), ALT_STACK, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
    let ss = libc::stack_t { ss_sp: p, ss_flags: 0, ss_size: ALT_STACK };
    libc::sigaltstack(&ss, null_mut());
}
unsafe fn free_alt_stack() {
    let mut old: libc::stack_t = std::mem::zeroed();
    let off = libc::stack_t { ss_sp: null_mut(), ss_flags: libc::SS_DISABLE, ss_size: 0 };
    libc::sigaltstack(&off, &mut old);
    libc::munmap(old.ss_sp, old.ss_size);
}

/// Makes the current thread, which C code created, a goroutine for the time of a call to Go.
/// Returns its previous signal mask, and whether it got a stack for signals.
pub unsafe fn adopt() -> (*mut G, libc::sigset_t, bool) {
    let g = Box::into_raw(Box::new(G::new(Box::leak(Box::default()))));
    (*g).status = Status::Running;
    (*g).adopted = true;
    (*g).set_thread();
    let mut ss: libc::stack_t = std::mem::zeroed();
    libc::sigaltstack(std::ptr::null(), &mut ss);
    let own_alt = ss.ss_flags & libc::SS_DISABLE != 0;
    if own_alt {
        alt_stack();
    }
    CURRENT.set(g);
    let (mut stop, mut mask) = (std::mem::zeroed(), std::mem::zeroed());
    libc::sigemptyset(&mut stop);
    libc::sigaddset(&mut stop, STOP_SIGNAL);
    libc::pthread_sigmask(libc::SIG_UNBLOCK, &stop, &mut mask);
    lock();
    (*g).link();
    unlock();
    (g, mask, own_alt)
}
pub unsafe fn abandon((g, mask, own_alt): (*mut G, libc::sigset_t, bool)) {
    lock();
    (*g).unlink();
    unlock();
    // From here on no stop signal is sent to this thread.
    libc::pthread_sigmask(libc::SIG_SETMASK, &mask, null_mut());
    CURRENT.set(null_mut());
    if own_alt {
        free_alt_stack();
    }
    G::free(g);
}

/// Starts a goroutine. The lock is held, which also keeps a collection from
/// missing `start` before the new goroutine is in the list. `parked` leaves it
/// waiting for `ready`.
pub unsafe fn spawn_locked(start: *const Code, system: bool, parked: bool) -> *mut G {
    let reused = IDLE;
    let g = if reused.is_null() {
        Box::into_raw(Box::new(G::new(Box::leak(Box::default()))))
    } else {
        IDLE = (*reused).next;
        NIDLE -= 1;
        let old = &*reused;
        let new = G { thread: old.thread, tid: old.tid, stack_lo: old.stack_lo, stack_hi: old.stack_hi, base: old.base, ..G::new(old.wake) };
        reused.write(new);
        reused
    };
    (*g).status = if parked { Status::Parked } else { Status::Starting };
    (*g).start = start;
    (*g).system = system;
    (*g).link();
    if !reused.is_null() {
        if !parked {
            wake(g);
        }
        return g;
    }
    (*g).wake.store(if parked { WAIT } else { GO }, Relaxed);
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
        // Others must be able to end, and the new goroutine is complete.
        unlock();
        libc::usleep(1000);
        lock();
    }
    libc::pthread_attr_destroy(&mut attr);
    g
}

extern "C" fn thread_main(arg: *mut libc::c_void) -> *mut libc::c_void {
    unsafe {
        let g: *mut G = arg.cast();
        CURRENT.set(g);
        alt_stack();
        lock();
        (*g).set_thread();
        unlock();
        rt_thread_run(g.cast(), &mut (*g).base);

        // No stop signal is sent to this thread any more.
        free_alt_stack();
        CURRENT.set(null_mut());
        G::free(g);
        null_mut()
    }
}

// A goroutine ends anywhere in its stack. These go back to its beginning: rt_thread_again to run
// the next one, rt_thread_return to have rt_thread_run return.
std::arch::global_asm!(
    "rt_thread_run:",
    "push rbp", "push rbx", "push r12", "push r13", "push r14", "push r15", "sub rsp, 8",
    "mov [rsi], rsp", "xor ebp, ebp", "call {run}", "ud2",
    "rt_thread_again:",
    "mov rsp, rsi", "xor ebp, ebp", "call {run_again}", "ud2",
    "rt_thread_return:",
    "mov rsp, rdi", "add rsp, 8", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp", "ret",
    run = sym run, run_again = sym run_again,
);
extern "C" {
    fn rt_thread_run(g: *mut u8, base: *mut usize);
    fn rt_thread_again(g: *mut u8, base: usize) -> !;
    fn rt_thread_return(base: usize) -> !;
}

/// Runs the goroutine as soon as it is woken.
unsafe extern "C" fn run(g: *mut G) -> ! {
    while (*g).wake.load(Acquire) != GO {
        let _ = (*g).wake.compare_exchange(WAIT, ASLEEP, Relaxed, Relaxed);
        futex_wait((*g).wake, ASLEEP);
    }
    lock();
    (*g).status = Status::Running;
    (*g).resuming.store(false, SeqCst);
    unlock();
    // A Go function that calls the closure.
    (crate::program().hooks.goexit)((*g).start);
    finish()
}

unsafe extern "C" fn run_again(g: *mut G) -> ! {
    // The unused part of the stack may have become large.
    let (low, here) = ((*g).stack_lo, addr_of!(g) as usize & !4095);
    libc::madvise(low as _, here - low - (64 << 10), libc::MADV_DONTNEED);
    run(g)
}

/// Threads whose goroutine has ended, linked by `next`.
static mut IDLE: *mut G = null_mut();
static mut NIDLE: usize = 0;
const MAX_IDLE: usize = 1000;

/// Ends the current goroutine.
pub unsafe fn finish() -> ! {
    let g = getg();
    if (*g).adopted {
        crate::fatal("runtime.Goexit called in a thread that was not created by the Go runtime");
    }
    lock();
    (*g).unlink();
    check_deadlock();
    if NIDLE < MAX_IDLE && (*g).locked == 0 {
        // Starting a thread takes long, so it waits for another goroutine.
        (*g).wake.store(WAIT, Relaxed);
        (*g).next = IDLE;
        IDLE = g;
        NIDLE += 1;
        unlock();
        rt_thread_again(g.cast(), (*g).base);
    }
    unlock();
    rt_thread_return((*g).base)
}

/// Reports that nothing can ever run again.
unsafe fn check_deadlock() {
    // Threads of C code may still call Go; the oracle is silent then, too.
    if RUNNING == 0 && SLEEPING == 0 && !crate::cgo::enabled() && !crate::timer::pending() {
        if USER == 0 {
            fatal_all("no goroutines (main called runtime.Goexit) - deadlock!");
        }
        fatal_all("all goroutines are asleep - deadlock!");
    }
}

/// rt_go, with its return address.
pub unsafe extern "C" fn go(closure: *const Code, pc: usize) {
    if closure.is_null() {
        crate::fatal("go of nil func value");
    }
    lock();
    let g = spawn_locked(closure, false, false);
    (*g).parent = (*getg()).id;
    (*g).go_pc = pc;
    unlock();
}
#[no_mangle]
pub unsafe extern "C" fn rt_go_system(closure: *const Code) {
    lock();
    spawn_locked(closure, true, false);
    unlock();
}

extern "C" fn main_start() {
    unsafe {
        let (argc, argv) = crate::ARGS;
        (crate::program().hooks.main)(argc, argv, crate::program().start)
    }
}

pub unsafe fn run_main() -> ! {
    MAIN_THREAD.store(libc::pthread_self() as usize, Relaxed);
    static MAIN: extern "C" fn() = main_start;
    lock();
    spawn_locked(addr_of!(MAIN).cast(), false, false);
    unlock();
    loop {
        libc::pause();
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_getg() -> *mut u8 {
    (*getg()).go
}
#[no_mangle]
pub unsafe extern "C" fn rt_setg(p: *mut u8) {
    (*getg()).go = p;
}
#[no_mangle]
pub unsafe extern "C" fn rt_goid() -> u64 {
    (*getg()).id
}
#[no_mangle]
pub unsafe extern "C" fn rt_stack() -> Pair {
    Pair((*getg()).stack_lo, (*getg()).stack_hi)
}
#[no_mangle]
pub unsafe extern "C" fn rt_gcount() -> usize {
    std::ptr::read_volatile(addr_of!(USER))
}
/// The signal that led to the current panic, for overlay/runtime/panic.go.
#[no_mangle]
pub unsafe extern "C" fn rt_signal_info() -> *mut usize {
    addr_of_mut!((*getg()).signal).cast()
}
/// Adds to the number of calls of LockOSThread.
#[no_mangle]
pub unsafe extern "C" fn rt_lock_thread(n: i32) {
    let g = getg();
    (*g).locked = (*g).locked.saturating_add_signed(n);
}
/// Upper limit for the length of the list of goroutines, while the lock is held.
pub unsafe fn count() -> usize {
    THREADS
}
/// Was this stopped goroutine in a system call? Waiting for the lock does not count.
pub unsafe fn in_syscall(g: *const G) -> bool {
    if (*g).status != Status::Running || (*g).context.is_null() {
        return false;
    }
    let regs = &(*(*g).context).uc_mcontext.gregs;
    let pc = regs[libc::REG_RIP as usize] as *const u8;
    let is = |p: *const u8| *p == 0x0f && *p.add(1) == 0x05;
    // A call to be restarted has its number in rax again.
    if is(pc) { regs[libc::REG_RAX as usize] != libc::SYS_futex } else { is(pc.sub(2)) }
}
#[no_mangle]
pub unsafe extern "C" fn rt_threads() -> usize {
    std::ptr::read_volatile(addr_of!(THREADS))
}

// ---- parking

const SPINS: usize = 400;

/// Blocks the current goroutine until `ready`. Called with the lock held;
/// returns without it.
pub unsafe fn park(reason: &'static str) {
    park_until(i64::MAX, reason)
}
/// The same if only goroutines of the same bubble can end the wait ("durably blocked",
/// isIdleInSynctest).
pub unsafe fn park_idle(reason: &'static str) {
    (*getg()).idle = !(*getg()).bubble.is_null();
    park(reason)
}
/// The same until a time of CLOCK_MONOTONIC at most.
pub unsafe fn park_until(deadline: i64, reason: &'static str) {
    let g = getg();
    (*g).reason = reason;
    (*g).since = 0;
    (*g).deadline = deadline;
    crate::gc::rt_with_regs(park_at);
}
unsafe extern "C" fn park_at(sp: usize) {
    wait_parked(sp);
    (*getg()).resuming.store(false, SeqCst);
}
unsafe fn wait_parked(sp: usize) {
    let g = getg();
    (*g).sp = sp;
    (*g).status = Status::Parked;
    (*g).wake.store(WAIT, Relaxed);
    // Too much memory if many have them.
    if THREADS > 64 {
        (*g).cache.flush();
    }
    RUNNING -= 1;
    if (*g).idle {
        bubble::count((*g).bubble, 0, -1);
    }
    check_deadlock();
    let spare = RUNNING < MAXPROCS.load(Relaxed);
    unlock();
    if spare {
        // Goroutines that take turns are woken soon; the kernel takes much longer for that.
        for _ in 0..SPINS {
            if (*g).wake.load(Acquire) == GO {
                return;
            }
            std::hint::spin_loop();
        }
    }
    while (*g).wake.load(Acquire) != GO {
        let left = (*g).deadline.saturating_sub(crate::os::rt_nanotime());
        if left <= 0 {
            // Here the published registers are still on the stack.
            lock();
            if (*g).status == Status::Parked {
                (*g).status = Status::Running;
                (*g).sp = 0;
                RUNNING += 1;
            }
            return unlock();
        }
        let _ = (*g).wake.compare_exchange(WAIT, ASLEEP, Relaxed, Relaxed);
        futex_wait_for((*g).wake, ASLEEP, left);
    }
}
/// Blocks the current goroutine for `ns` nanoseconds.
#[no_mangle]
pub unsafe extern "C" fn rt_sleep(ns: i64) {
    lock();
    SLEEPING += 1;
    park_until(crate::os::rt_nanotime().saturating_add(ns), "sleep");
    lock();
    SLEEPING -= 1;
    unlock();
}
/// Counts goroutines that wait for something outside of the program.
pub unsafe fn external(n: isize) {
    lock();
    SLEEPING = SLEEPING.wrapping_add_signed(n);
    unlock();
}
/// The current goroutine never parks and does not count as running: it serves others.
#[no_mangle]
pub unsafe extern "C" fn rt_background() {
    lock();
    RUNNING -= 1;
    check_deadlock();
    unlock();
}
/// Makes a parked goroutine runnable. Called with the lock held, so it cannot
/// happen during a collection.
pub unsafe fn ready(g: *mut G) {
    if std::mem::take(&mut (*g).idle) {
        bubble::count((*g).bubble, 0, 1);
    }
    (*g).status = Status::Running;
    (*g).sp = 0;
    RUNNING += 1;
    (*g).resuming.store(true, SeqCst);
    wake(g);
}

// ---- before an explicit collection

/// Is the thread asleep in the kernel?
unsafe fn blocked(g: *const G) -> bool {
    let path = format!("/proc/self/task/{}/stat\0", (*g).tid);
    let fd = libc::open(path.as_ptr().cast(), libc::O_RDONLY | libc::O_CLOEXEC);
    let mut b = [0u8; 64];
    let n = if fd < 0 { 0 } else { libc::read(fd, b.as_mut_ptr().cast(), b.len()).max(0) as usize };
    if fd >= 0 {
        libc::close(fd);
    }
    // "tid (name) state". Without /proc there is no telling, and no reason to wait.
    let state = b[..n].iter().rposition(|c| *c == b')').and_then(|i| b.get(i + 2));
    state.is_none_or(|s| *s == b'S')
}

/// Waits until each of the other goroutines has parked, ended, blocked in the kernel
/// or computed for a while since the call.
///
/// Programs expect runtime.GC to find what goroutines no longer use, even those that
/// have only just been woken, since the oracle knows which variables are live. Here
/// stacks are scanned conservatively, and a goroutine that was made ready keeps the
/// frames it blocked in until its thread runs. On a loaded machine that takes
/// arbitrarily long, so what counts is the processor time of the thread and not the
/// time that passes. Every wait ends: a thread that is not blocked gets processor
/// time and the lock sooner or later, and goroutines in this function are asleep
/// most of the time, so that they do not wait for each other.
pub unsafe fn settle() {
    const ENOUGH: i64 = 100_000;
    let used = |g: *const G| {
        let (mut clock, mut t): (_, libc::timespec) = (0, std::mem::zeroed());
        // The thread exists, since goroutines leave the list before it ends.
        libc::pthread_getcpuclockid((*g).thread, &mut clock);
        libc::clock_gettime(clock, &mut t);
        t.tv_sec * 1_000_000_000 + t.tv_nsec
    };
    // Goroutines to wait for, the youngest first like ALL, and the time they had used
    // when first seen running.
    let mut waiting: Option<Vec<(u64, Option<i64>)>> = None;
    loop {
        lock();
        let (me, mut g, mut left) = (getg(), ALL, vec![]);
        while !g.is_null() {
            let id = (*g).id;
            let before = match &waiting {
                None => Some(None),
                Some(w) => w.binary_search_by(|x| id.cmp(&x.0)).ok().map(|i| w[i].1),
            };
            if let (Some(before), true) = (before, g != me) {
                match (*g).status {
                    Status::Parked | Status::Foreign => {}
                    // Gets at least to the lock.
                    Status::Starting => left.push((id, None)),
                    // Its thread is woken after the lock has been released.
                    Status::Running if (*g).resuming.load(SeqCst) => left.push((id, None)),
                    // Will get the lock; the time spent on that is no progress.
                    Status::Running if (*g).locking.load(SeqCst) => left.push((id, None)),
                    Status::Running => {
                        let now = used(g);
                        let before = before.unwrap_or(now);
                        // Asleep for the lock by now? It sets `locking` before.
                        if now - before < ENOUGH && (!blocked(g) || (*g).locking.load(SeqCst)) {
                            left.push((id, Some(before)));
                        }
                    }
                }
            }
            g = (*g).next;
        }
        unlock();
        if left.is_empty() {
            return;
        }
        waiting = Some(left);
        // Leaves the processor and the lock to the others.
        crate::os::rt_usleep(10);
    }
}

// ---- stopping the world (with the lock held)

/// Is any stopped goroutine pinned to a processor?
pub unsafe fn any_pinned() -> bool {
    let mut g = ALL;
    while !g.is_null() {
        if (*g).pins > 0 {
            return true;
        }
        g = (*g).next;
    }
    false
}

static STOPPED: AtomicUsize = AtomicUsize::new(0);
static EPOCH: AtomicU32 = AtomicU32::new(0);

/// Handler of STOP_SIGNAL.
pub extern "C" fn stop_handler(_: i32, _: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    unsafe {
        let errno = *libc::__errno_location();
        let g = getg();
        let call = THREAD_SYSCALL.load(Acquire);
        if !call.is_null() {
            let r = raw_syscall(&*call);
            if r != ((*call)[7], 0) {
                // The state of the process is inconsistent.
                crate::write_stderr(b"AllThreadsSyscall results differ between threads\n");
                crate::fatal("AllThreadsSyscall6 results differ between threads; runtime corrupted");
            }
            STOPPED.fetch_add(1, AcqRel);
        } else if !g.is_null() && (*g).busy.get() {
            (*g).stop.set(true);
        } else if !g.is_null() {
            let uc: *mut libc::ucontext_t = uc.cast();
            (*g).sp = (*uc).uc_mcontext.gregs[libc::REG_RSP as usize] as usize;
            (*g).context = uc;
            stay_stopped();
        }
        *libc::__errno_location() = errno;
    }
}

/// With `sp` published, waits until the collection ends.
unsafe fn stay_stopped() {
    let e = EPOCH.load(Acquire);
    STOPPED.fetch_add(1, AcqRel);
    while EPOCH.load(Acquire) == e {
        futex_wait(&EPOCH, e);
    }
    STOPPED.fetch_sub(1, AcqRel);
}
unsafe extern "C" fn stop_at(sp: usize) {
    (*getg()).sp = sp;
    stay_stopped();
}
/// Runs `f`, which must be short and take no locks, without being stopped meanwhile. `g` is the
/// current goroutine.
#[inline]
pub unsafe fn uninterrupted<T>(g: *mut G, f: impl FnOnce() -> T) -> T {
    (*g).busy.set(true);
    compiler_fence(SeqCst);
    let r = f();
    compiler_fence(SeqCst);
    (*g).busy.set(false);
    compiler_fence(SeqCst);
    if (*g).stop.get() {
        (*g).stop.set(false);
        crate::gc::rt_with_regs(stop_at);
    }
    r
}

pub unsafe fn stop_world() {
    let me = getg();
    // Stragglers of the previous collection must have left the handler.
    while STOPPED.load(Acquire) != 0 {
        libc::sched_yield();
    }
    let now = crate::os::rt_nanotime();
    let (mut n, mut g) = (0, ALL);
    while !g.is_null() {
        if g != me && (*g).status == Status::Running {
            n += 1;
            libc::pthread_kill((*g).thread, STOP_SIGNAL);
        } else if (*g).status == Status::Parked && (*g).since == 0 {
            (*g).since = now;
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

// ---- system calls on every thread

/// Arguments and result of a system call that each thread makes in the handler of STOP_SIGNAL.
static THREAD_SYSCALL: AtomicPtr<[usize; 8]> = AtomicPtr::new(null_mut());
static MAIN_THREAD: AtomicUsize = AtomicUsize::new(0);

/// Result and errno.
unsafe fn raw_syscall(a: &[usize; 8]) -> (usize, usize) {
    match libc::syscall(a[0] as i64, a[1], a[2], a[3], a[4], a[5], a[6]) {
        -1 => (usize::MAX, *libc::__errno_location() as usize),
        r => (r as usize, 0),
    }
}

/// Port of syscall_runtime_doAllThreadsSyscall (os_linux.go). Returns the errno of the first
/// call, after which no other thread makes it.
#[no_mangle]
pub unsafe extern "C" fn rt_all_threads_syscall(a: *mut [usize; 8]) -> usize {
    // New threads inherit the state of their creator at a time that cannot be known.
    let starting = || {
        let mut g = first_g();
        while !g.is_null() && (*g).thread != 0 {
            g = (*g).next;
        }
        !g.is_null()
    };
    lock();
    while starting() {
        unlock();
        libc::sched_yield();
        lock();
    }
    let (r, errno) = raw_syscall(&*a);
    if errno == 0 {
        (*a)[7] = r;
        while STOPPED.load(Acquire) != 0 {
            libc::sched_yield();
        }
        THREAD_SYSCALL.store(a, Release);
        libc::pthread_kill(MAIN_THREAD.load(Relaxed) as _, STOP_SIGNAL);
        let mut n = 1;
        for list in [first_g(), IDLE] {
            let mut g = list;
            while !g.is_null() {
                if g != getg() {
                    n += 1;
                    libc::pthread_kill((*g).thread, STOP_SIGNAL);
                }
                g = (*g).next;
            }
        }
        while STOPPED.load(Acquire) != n {
            libc::sched_yield();
        }
        THREAD_SYSCALL.store(null_mut(), Release);
        STOPPED.store(0, Release);
    }
    unlock();
    errno
}

// ---- processors: numbers that goroutines hold for short times, for sync.Pool

static MAXPROCS: AtomicUsize = AtomicUsize::new(0);
const MAX_PROCS: usize = 1024;
static PROCS: [AtomicU32; MAX_PROCS] = [const { AtomicU32::new(0) }; MAX_PROCS];

/// Sets the number of processors if `n` > 0; returns the previous one.
#[no_mangle]
pub unsafe extern "C" fn rt_gomaxprocs(n: i64) -> i64 {
    let mut old = MAXPROCS.load(Relaxed);
    if old == 0 {
        old = crate::os::rt_numcpu() as usize;
        let _ = MAXPROCS.compare_exchange(0, old, Relaxed, Relaxed);
    }
    if n > 0 {
        MAXPROCS.store((n as usize).min(MAX_PROCS), Relaxed);
    }
    old as i64
}
#[no_mangle]
pub unsafe extern "C" fn rt_proc_pin() -> usize {
    let g = getg();
    (*g).pins += 1;
    if (*g).pins > 1 {
        return (*g).pin - 1;
    }
    let n = match MAXPROCS.load(Relaxed) {
        0 => rt_gomaxprocs(0) as usize,
        n => n,
    };
    // Preferably the same as before.
    let mut p = (*g).pin.saturating_sub(1);
    loop {
        for _ in 0..n {
            p %= n;
            if PROCS[p].load(Relaxed) == 0 && PROCS[p].compare_exchange(0, 1, Acquire, Relaxed).is_ok() {
                (*g).pin = p + 1;
                return p;
            }
            p += 1;
        }
        libc::sched_yield();
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_proc_unpin() {
    let g = getg();
    (*g).pins -= 1;
    if (*g).pins == 0 {
        PROCS[(*g).pin - 1].store(0, Release);
    }
}

// ---- coroutines: goroutines that run only while another one waits for them

/// First part of struct coro in overlay/runtime/proc.go.
#[repr(C)]
pub struct Coro {
    /// The goroutine that the next switch resumes; null when the coroutine has ended.
    g: *mut G,
}
#[no_mangle]
pub unsafe extern "C" fn rt_coro_new(c: *mut Coro, start: *const Code, pc: usize) {
    lock();
    let g = spawn_locked(start, false, true);
    (*g).parent = (*getg()).id;
    (*g).go_pc = pc;
    (*c).g = g;
    unlock();
}
#[no_mangle]
pub unsafe extern "C" fn rt_coro_switch(c: *mut Coro) -> bool {
    lock();
    let next = (*c).g;
    if next.is_null() {
        unlock();
        return false;
    }
    (*c).g = getg();
    ready(next);
    park_idle("coroutine");
    true
}
/// The last switch of a coroutine, which then ends.
#[no_mangle]
pub unsafe extern "C" fn rt_coro_exit(c: *mut Coro) {
    lock();
    let next = (*c).g;
    (*c).g = null_mut();
    // The other goroutine must not find this one in the count any more.
    (*getg()).system = true;
    USER -= 1;
    ready(next);
    unlock();
}
