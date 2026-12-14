//! Timers. Oracle: runtime/time.go, with one heap for the whole program.
//!
//! Like there, a timer with a channel is in the heap only while a goroutine
//! waits on the channel. Otherwise operations on the channel find out whether it
//! has expired. So unreferenced tickers can be collected, and after Stop or Reset
//! nothing stale is received.

use crate::chan::{drain, Case, Chan};
use crate::gc::reserve;
use crate::os::rt_nanotime;
use crate::sched::{self, getg, lock, unlock, G};
use std::ptr::{addr_of, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::*};

/// First part of struct timer in overlay/runtime/time.go.
#[repr(C)]
pub struct Timer {
    /// Time of the next expiration; 0 if the timer is stopped.
    when: i64,
    period: i64,
    seq: usize,
    chan: *mut Chan,
    /// Position in the heap plus one, 0 if not there.
    index: usize,
    /// Goroutines waiting on the channel.
    blocked: u32,
    /// Sends decided here that rtRunTimer has not finished.
    sending: AtomicU32,
}

/// Binary heap ordered by `when`, in memory of its own that the collector scans.
static mut HEAP: *mut *mut Timer = null_mut();
static mut LEN: usize = 0;
/// The goroutine running timers (rtTimers), if it waits in `rt_timer_next`.
static mut WAITING: *mut G = null_mut();
static mut STARTED: bool = false;

pub unsafe fn pending() -> bool {
    LEN > 0
}
/// Memory range that holds pointers to timers.
pub unsafe fn roots() -> (usize, usize) {
    (HEAP as usize, LEN * 8)
}

unsafe fn at(i: usize) -> *mut Timer {
    *HEAP.add(i)
}
unsafe fn put(i: usize, t: *mut Timer) {
    *HEAP.add(i) = t;
    (*t).index = i + 1;
}
unsafe fn sift(mut i: usize) {
    let t = at(i);
    while i > 0 && (*at((i - 1) / 2)).when > (*t).when {
        put(i, at((i - 1) / 2));
        i = (i - 1) / 2;
    }
    loop {
        let mut c = 2 * i + 1;
        if c >= LEN {
            break;
        }
        if c + 1 < LEN && (*at(c + 1)).when < (*at(c)).when {
            c += 1;
        }
        if (*at(c)).when >= (*t).when {
            break;
        }
        put(i, at(c));
        i = c;
    }
    put(i, t);
}

/// Puts the timer where it belongs after a change. The lock is held.
unsafe fn update(t: *mut Timer) {
    let wanted = (*t).when > 0 && ((*t).chan.is_null() || (*t).blocked > 0);
    if wanted {
        if (*t).index == 0 {
            if HEAP.is_null() {
                HEAP = reserve(8 << 32).cast();
            }
            LEN += 1;
            put(LEN - 1, t);
        }
        sift((*t).index - 1);
        if !STARTED {
            STARTED = true;
            sched::spawn_locked(addr_of!(crate::program().hooks.timers), true, false);
        } else if at(0) == t && !WAITING.is_null() {
            sched::ready(WAITING);
            WAITING = null_mut();
        }
    } else if (*t).index != 0 {
        let i = (*t).index - 1;
        (*t).index = 0;
        LEN -= 1;
        if i < LEN {
            put(i, at(LEN));
            sift(i);
        }
    }
}

/// Moves an expired timer on to its next expiration. The lock is held.
unsafe fn fire(t: *mut Timer, now: i64) -> (usize, i64) {
    let delta = now - (*t).when;
    (*t).when = if (*t).period > 0 { (*t).when.saturating_add((*t).period * (1 + delta / (*t).period)) } else { 0 };
    if !(*t).chan.is_null() {
        (*t).sending.fetch_add(1, SeqCst);
    }
    update(t);
    ((*t).seq, delta)
}

/// Waits for the next timer of the heap to expire.
#[no_mangle]
pub unsafe extern "C" fn rt_timer_next(seq: *mut usize, delta: *mut i64) -> *mut Timer {
    loop {
        lock();
        let now = rt_nanotime();
        if LEN > 0 && (*at(0)).when <= now {
            let t = at(0);
            (*seq, *delta) = fire(t, now);
            unlock();
            return t;
        }
        WAITING = getg();
        sched::park_until(if LEN > 0 { (*at(0)).when } else { i64::MAX });
        lock();
        WAITING = null_mut();
        unlock();
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_timer_init(t: *mut Timer, c: *mut Chan) {
    (*t).chan = c;
    (*c).timer = t;
}

/// Sets or stops (`when` = 0) a timer and returns whether it was pending. For
/// timers with a channel the caller holds sendLock.
#[no_mangle]
pub unsafe extern "C" fn rt_timer_set(t: *mut Timer, when: i64, period: i64) -> bool {
    lock();
    let mut pending = (*t).when > 0;
    (*t).when = when;
    (*t).period = period;
    if !(*t).chan.is_null() {
        // Sends that have not got sendLock yet will see this and do nothing.
        (*t).seq += 1;
        if (*t).sending.load(SeqCst) > 0 && period == 0 {
            pending = true;
        }
        if drain((*t).chan) {
            pending = true;
        }
    }
    update(t);
    unlock();
    pending
}

/// Sets a timer without a channel; `seq` is passed to its function.
#[no_mangle]
pub unsafe extern "C" fn rt_timer_modify(t: *mut Timer, when: i64, period: i64, seq: usize) {
    lock();
    (*t).when = when;
    (*t).period = period;
    (*t).seq = seq;
    update(t);
    unlock();
}

/// Before an operation on a channel: sends the value of its timer if that has
/// expired. Timers in the heap are the business of `rt_timer_next`.
pub unsafe fn run_channel_timer(c: &Case) {
    if c.ch.is_null() || c.send != 0 || (*c.ch).timer.is_null() {
        return;
    }
    let t = (*c.ch).timer;
    lock();
    let now = rt_nanotime();
    if (*t).index != 0 || (*t).when == 0 || (*t).when > now {
        return unlock();
    }
    let (seq, delta) = fire(t, now);
    unlock();
    (crate::program().hooks.run_timer)(t, seq, delta);
}
/// A goroutine starts (1) or ends (-1) to wait on a channel. The lock is held.
pub unsafe fn block(c: &Case, n: i32) {
    if !c.ch.is_null() && c.send == 0 && !(*c.ch).timer.is_null() {
        let t = (*c.ch).timer;
        (*t).blocked = (*t).blocked.wrapping_add_signed(n);
        update(t);
    }
}
