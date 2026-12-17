//! Locks and notes of the runtime, based on futexes. Oracle: lock_futex.go.
//!
//! A goroutine that holds a lock is not preempted, as `M::locks` is not 0, and must not block.

use crate::asm::getg;
use crate::os::rt_nanotime;
use crate::runtime2::{Mutex, Note};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

const UNLOCKED: usize = 0;
const LOCKED: usize = 1;
/// Locked, and somebody may sleep.
const SLEEPING: usize = 2;

/// Sleeps while `*a == v`, for `ns` nanoseconds at most if that is not negative.
pub unsafe fn futexsleep(a: *const AtomicU32, v: u32, ns: i64) {
    let t = libc::timespec { tv_sec: ns / 1_000_000_000, tv_nsec: ns % 1_000_000_000 };
    let t = if ns < 0 { std::ptr::null() } else { &raw const t };
    libc::syscall(libc::SYS_futex, a, libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG, v, t);
}
pub unsafe fn futexwakeup(a: *const AtomicU32, n: i32) {
    libc::syscall(libc::SYS_futex, a, libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG, n);
}

pub unsafe fn lock(l: *const Mutex) {
    let gp = getg();
    if !gp.is_null() {
        (*(*gp).m).locks += 1;
    }
    let key = &(*l).key;
    if key.compare_exchange(UNLOCKED, LOCKED, Acquire, Relaxed).is_err() {
        lock_slow(key);
    }
}
// ---- contention of these locks, in the mutex profile and /sync/mutex/wait/total. Oracle: lock_spinbit.go, which blames
// the M that releases a lock for the time others waited for it (design/o4/08-compatibility.md, E).

/// Waiters note when they began to sleep, by the address of the lock; collisions lose the record.
const WAITS: usize = 256;
static WAIT_ADDR: [AtomicUsize; WAITS] = [const { AtomicUsize::new(0) }; WAITS];
static WAIT_START: [std::sync::atomic::AtomicI64; WAITS] = [const { std::sync::atomic::AtomicI64::new(0) }; WAITS];
/// runtime.mutexprofilerate of the Go part, once it has given it.
static PROFILE_RATE: std::sync::atomic::AtomicPtr<i64> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

#[no_mangle]
pub extern "C" fn rt_lock_profile_rate(rate: *mut i64) {
    PROFILE_RATE.store(rate, Release);
}
fn profiling() -> bool {
    let p = PROFILE_RATE.load(Relaxed);
    !p.is_null() && unsafe { std::ptr::read_volatile(p) } != 0
}
fn wait_slot(key: &AtomicUsize) -> usize {
    let a = key as *const AtomicUsize as usize;
    (a >> 3 ^ a >> 11) % WAITS
}
/// The M that releases a lock that others wait for: the time since the first of them began to wait goes into its record.
#[cold]
unsafe fn contended_unlock(key: &AtomicUsize) {
    let i = wait_slot(key);
    let a = key as *const AtomicUsize as usize;
    if WAIT_ADDR[i].load(Acquire) != a {
        return;
    }
    let start = WAIT_START[i].load(Relaxed);
    if WAIT_ADDR[i].compare_exchange(a, 0, AcqRel, Relaxed).is_err() || !profiling() {
        return;
    }
    let gp = getg();
    if gp.is_null() {
        return;
    }
    (crate::program().hooks.record_unlock)(rt_nanotime() - start);
    (*(*gp).m).lock_prof_pending = true;
}

#[cold]
unsafe fn lock_slow(key: &AtomicUsize) {
    let since = rt_nanotime();
    lock_wait(key);
    let waited = rt_nanotime() - since;
    if waited > 0 {
        crate::proc::rt_mutex_wait_time.fetch_add(waited, Relaxed);
    }
}
unsafe fn lock_wait(key: &AtomicUsize) {
    // Once somebody has slept here, the lock stays in the state SLEEPING when taken.
    let mut wait = LOCKED;
    loop {
        for i in 0..5 {
            while key.load(Relaxed) == UNLOCKED {
                if key.compare_exchange(UNLOCKED, wait, Acquire, Relaxed).is_ok() {
                    return;
                }
            }
            if i < 4 {
                (0..30).for_each(|_| std::hint::spin_loop());
            } else {
                libc::sched_yield();
            }
        }
        if key.swap(SLEEPING, Acquire) == UNLOCKED {
            return;
        }
        wait = SLEEPING;
        let i = wait_slot(key);
        if WAIT_ADDR[i].load(Relaxed) == 0 {
            WAIT_START[i].store(rt_nanotime(), Relaxed);
            let _ = WAIT_ADDR[i].compare_exchange(0, key as *const AtomicUsize as usize, Release, Relaxed);
        }
        futexsleep((key as *const AtomicUsize).cast(), SLEEPING as u32, -1);
    }
}
pub unsafe fn unlock(l: *const Mutex) {
    let key = &(*l).key;
    if key.swap(UNLOCKED, Release) == SLEEPING {
        futexwakeup((key as *const AtomicUsize).cast(), 1);
        contended_unlock(key);
    }
    let gp = getg();
    if !gp.is_null() {
        let mp = (*gp).m;
        if (*mp).lock_prof_pending && (*mp).locks == 1 {
            (*mp).lock_prof_pending = false;
            (crate::program().hooks.store_lock_profile)();
        }
        (*mp).locks -= 1;
        if (*mp).locks < 0 {
            crate::fatal("runtime·unlock: lock count");
        }
        if (*mp).locks == 0 && (*gp).preempt {
            crate::stack::request(gp);
        }
    }
}

// Go code calls these as lock2 and unlock2.
#[no_mangle]
pub unsafe extern "C" fn rt_lock(l: *const Mutex) {
    lock(l)
}
#[no_mangle]
pub unsafe extern "C" fn rt_unlock(l: *const Mutex) {
    unlock(l)
}
/// After `M::locks` has become 0 in releasem, if `G::preempt` is set.
#[no_mangle]
pub unsafe extern "C" fn rt_preempt_again() {
    crate::stack::request(getg());
}

pub fn noteclear(n: *const Note) {
    unsafe { (*n).key.store(0, SeqCst) }
}
pub unsafe fn notewakeup(n: *const Note) {
    if (*n).key.swap(1, SeqCst) != 0 {
        crate::fatal("notewakeup - double wakeup");
    }
    futexwakeup(&(*n).key, 1);
}
pub unsafe fn notesleep(n: *const Note) {
    while (*n).key.load(SeqCst) == 0 {
        futexsleep(&(*n).key, 0, -1);
    }
}
/// Returns whether the event has happened.
pub unsafe fn notetsleep(n: *const Note, ns: i64) -> bool {
    let deadline = rt_nanotime() + ns;
    loop {
        if (*n).key.load(SeqCst) != 0 {
            return true;
        }
        let left = deadline - rt_nanotime();
        if left <= 0 {
            return false;
        }
        futexsleep(&(*n).key, 0, left);
    }
}
