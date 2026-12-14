//! Bubbles of testing/synctest: groups of goroutines with a clock of their own, which
//! advances when all of them are blocked. Oracle: runtime/synctest.go, whose comments explain
//! the counters. Everything here needs the runtime lock.

use crate::gc::reserve;
use crate::sched::{self, getg, lock, ready, unlock, G};
use crate::timer::{self, Heap, Timer};
use crate::Code;
use std::ptr::{addr_of_mut, null_mut};

/// First part of struct synctestBubble in overlay/runtime/synctest.go.
#[repr(C)]
pub struct Bubble {
    pub now: i64,
    /// Without memory before and after `rt_bubble_run`.
    pub timers: Heap,
    /// Callers of Run and Wait, and the goroutine started by Run.
    root: *mut G,
    waiter: *mut G,
    main: *mut G,
    next: *mut Bubble,
    total: i64,
    running: i64,
    /// Other sources of activity.
    active: i64,
    /// Is a goroutine calling Wait?
    waiting: bool,
    /// Has `main` ended?
    done: bool,
}

const TIMERS: usize = 8 << 30;
/// Bubbles in `rt_bubble_run`.
static mut ALL: *mut Bubble = null_mut();

/// Calls `f` for the memory ranges that keep timers alive.
pub unsafe fn roots(mut f: impl FnMut(usize, usize)) {
    let mut b = ALL;
    while !b.is_null() {
        let (lo, n) = (*b).timers.range();
        f(lo, lo + n);
        b = (*b).next;
    }
}

/// The number of goroutines, and of those that are not durably blocked, changes.
pub unsafe fn count(b: *mut Bubble, total: i64, running: i64) {
    (*b).total += total;
    (*b).running += running;
    wake(b);
}
pub unsafe fn ended(g: *mut G) {
    let b = (*g).bubble;
    (*b).done |= g == (*b).main;
    count(b, -1, -1);
}

/// maybeWakeLocked, including what its callers do.
unsafe fn wake(b: *mut Bubble) {
    if (*b).running > 0 || (*b).active > 0 {
        return;
    }
    (*b).active += 1;
    let next = (*b).timers.wake_time();
    let due = next > 0 && next <= (*b).now;
    ready(if !due && !(*b).waiter.is_null() { (*b).waiter } else { (*b).root });
}

#[no_mangle]
pub unsafe extern "C" fn rt_bubble() -> *mut Bubble {
    (*getg()).bubble
}
#[no_mangle]
pub unsafe extern "C" fn rt_bubble_set(b: *mut Bubble) {
    (*getg()).bubble = b;
}

/// Enters a new bubble and starts its first goroutine.
#[no_mangle]
pub unsafe extern "C" fn rt_bubble_run(b: *mut Bubble, main: *const Code) {
    lock();
    let g = getg();
    (*g).bubble = b;
    (*b).root = g;
    ((*b).total, (*b).running, (*b).active) = (1, 1, 1);
    (*b).timers.data = reserve(TIMERS).cast();
    (*b).next = ALL;
    ALL = b;
    (*b).main = sched::spawn_locked(main, false, false);
    unlock();
}
/// Waits until all other goroutines are blocked and advances the clock to the next timer.
/// Returns false if there is nothing left to do.
#[no_mangle]
pub unsafe extern "C" fn rt_bubble_idle(b: *mut Bubble) -> bool {
    lock();
    (*b).active -= 1;
    sched::park_idle("synctest.Run"); // not for long if there is nobody else to wake
    lock();
    let next = (*b).timers.wake_time();
    let more = next != 0 && !(*b).done;
    if more {
        (*b).now = (*b).now.max(next);
    }
    unlock();
    more
}
/// Leaves the bubble. Returns the number of goroutines that are left in it, plus the highest
/// bit if its main goroutine has ended.
#[no_mangle]
pub unsafe extern "C" fn rt_bubble_end(b: *mut Bubble) -> u64 {
    lock();
    let mut link = addr_of_mut!(ALL);
    while *link != b {
        link = addr_of_mut!((**link).next);
    }
    *link = (*b).next;
    let data = std::mem::replace(&mut (*b).timers, Heap::new()).data;
    (*getg()).bubble = null_mut();
    let r = ((*b).total - 1) as u64 | ((*b).done as u64) << 63;
    unlock();
    libc::munmap(data.cast(), TIMERS);
    r
}

/// Waits until all other goroutines are blocked; false if somebody does already.
#[no_mangle]
pub unsafe extern "C" fn rt_bubble_wait(b: *mut Bubble) -> bool {
    lock();
    if (*b).waiting {
        unlock();
        return false;
    }
    (*b).waiting = true;
    (*b).waiter = getg();
    sched::park_idle("synctest.Wait");
    lock();
    (*b).active -= 1;
    (*b).waiter = null_mut();
    (*b).waiting = false;
    unlock();
    true
}
#[no_mangle]
pub unsafe extern "C" fn rt_bubble_active(b: *mut Bubble, n: i64) {
    lock();
    (*b).active += n;
    wake(b);
    unlock();
}

/// The next timer that has expired, or null.
#[no_mangle]
pub unsafe extern "C" fn rt_bubble_timer(b: *mut Bubble, seq: *mut usize, delta: *mut i64) -> *mut Timer {
    lock();
    let t = timer::expired(&(*b).timers, (*b).now, seq, delta);
    unlock();
    t
}
