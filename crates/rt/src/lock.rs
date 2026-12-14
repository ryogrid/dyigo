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
#[cold]
unsafe fn lock_slow(key: &AtomicUsize) {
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
        futexsleep((key as *const AtomicUsize).cast(), SLEEPING as u32, -1);
    }
}
pub unsafe fn unlock(l: *const Mutex) {
    let key = &(*l).key;
    if key.swap(UNLOCKED, Release) == SLEEPING {
        futexwakeup((key as *const AtomicUsize).cast(), 1);
    }
    let gp = getg();
    if !gp.is_null() {
        let mp = (*gp).m;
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
