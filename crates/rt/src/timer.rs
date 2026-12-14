//! Timers. Oracle: runtime/time.go, with one heap for the whole program.
//!
//! Like there, a timer with a channel is in the heap only while a goroutine
//! waits on the channel. Otherwise operations on the channel find out whether it
//! has expired. So unreferenced tickers can be collected, and after Stop or Reset
//! nothing stale is received.

use crate::bubble::Bubble;
use crate::chan::{drain, Case, Chan};
use crate::gc::reserve;
use crate::os::rt_nanotime;
use crate::sched::{self, getg, lock, unlock, G};
use std::ptr::{addr_of, addr_of_mut, null_mut};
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
    /// The bubble whose clock counts (isFake of the oracle), or null.
    bubble: *mut Bubble,
    /// Orders timers of bubbles that expire at the same time.
    rand: u32,
}

/// Binary heap ordered by `when`, in memory of its own that the collector scans.
#[repr(C)]
pub struct Heap {
    pub data: *mut *mut Timer,
    len: usize,
}
/// The timers outside of bubbles.
static mut HEAP: Heap = Heap::new();
/// The goroutine running timers (rtTimers), if it waits in `rt_timer_next`.
static mut WAITING: *mut G = null_mut();
static mut STARTED: bool = false;

pub unsafe fn pending() -> bool {
    HEAP.len > 0
}
/// Memory range that holds pointers to timers.
pub unsafe fn roots() -> (usize, usize) {
    (*addr_of!(HEAP)).range()
}

impl Heap {
    pub const fn new() -> Heap {
        Heap { data: null_mut(), len: 0 }
    }
    pub fn range(&self) -> (usize, usize) {
        (self.data as usize, self.len * 8)
    }
    /// When the first timer expires; 0 if there is none.
    pub unsafe fn wake_time(&self) -> i64 {
        if self.len == 0 { 0 } else { (*self.at(0)).when }
    }
    unsafe fn at(&self, i: usize) -> *mut Timer {
        *self.data.add(i)
    }
    unsafe fn put(&mut self, i: usize, t: *mut Timer) {
        *self.data.add(i) = t;
        (*t).index = i + 1;
    }
    unsafe fn less(&self, i: usize, t: *mut Timer) -> bool {
        let a = self.at(i);
        ((*a).when, (*a).rand) < ((*t).when, (*t).rand)
    }
    unsafe fn sift(&mut self, mut i: usize) {
        let t = self.at(i);
        while i > 0 && !self.less((i - 1) / 2, t) {
            self.put(i, self.at((i - 1) / 2));
            i = (i - 1) / 2;
        }
        loop {
            let mut c = 2 * i + 1;
            if c >= self.len {
                break;
            }
            if c + 1 < self.len && self.less(c + 1, self.at(c)) {
                c += 1;
            }
            if !self.less(c, t) {
                break;
            }
            self.put(i, self.at(c));
            i = c;
        }
        self.put(i, t);
    }
}

/// Puts the timer where it belongs after a change. The lock is held.
unsafe fn update(t: *mut Timer) {
    let global = (*t).bubble.is_null();
    let h = if global { &mut *addr_of_mut!(HEAP) } else { &mut (*(*t).bubble).timers };
    if h.data.is_null() {
        if !global {
            return; // the bubble has ended
        }
        h.data = reserve(8 << 32).cast();
    }
    let wanted = (*t).when > 0 && ((*t).chan.is_null() || (*t).blocked > 0 || !global);
    if wanted {
        if !global {
            (*t).rand = crate::gc::random() as u32;
        }
        if (*t).index == 0 {
            h.len += 1;
            h.put(h.len - 1, t);
        }
        h.sift((*t).index - 1);
        if !global {
            return;
        }
        if !STARTED {
            STARTED = true;
            sched::spawn_locked(addr_of!(crate::program().hooks.timers), true, false);
        } else if h.at(0) == t && !WAITING.is_null() && (*WAITING).status == sched::Status::Parked {
            // Not if its time has just come: it runs already, will look at the heap
            // again, and must not be counted twice as running.
            sched::ready(WAITING);
            WAITING = null_mut();
        }
    } else if (*t).index != 0 {
        let i = (*t).index - 1;
        (*t).index = 0;
        h.len -= 1;
        if i < h.len {
            h.put(i, h.at(h.len));
            h.sift(i);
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

/// Takes a timer that has expired.
pub unsafe fn expired(h: *const Heap, now: i64, seq: *mut usize, delta: *mut i64) -> *mut Timer {
    let next = (*h).wake_time();
    if next == 0 || next > now {
        return null_mut();
    }
    let t = (*h).at(0);
    (*seq, *delta) = fire(t, now);
    t
}

/// Takes this timer if it has expired. For timers in bubbles, which the current goroutine runs
/// if they are set to a time that is not in the future (timer.modify).
#[no_mangle]
pub unsafe extern "C" fn rt_timer_due(t: *mut Timer, seq: *mut usize, delta: *mut i64) -> bool {
    lock();
    let now = (*(*t).bubble).now;
    let due = (*t).when > 0 && (*t).when <= now;
    if due {
        (*seq, *delta) = fire(t, now);
    }
    unlock();
    due
}

/// Waits for the next timer of the heap to expire.
#[no_mangle]
pub unsafe extern "C" fn rt_timer_next(seq: *mut usize, delta: *mut i64) -> *mut Timer {
    loop {
        lock();
        let t = expired(addr_of!(HEAP), rt_nanotime(), seq, delta);
        if !t.is_null() {
            unlock();
            return t;
        }
        WAITING = getg();
        let next = (*addr_of!(HEAP)).wake_time();
        sched::park_until(if next > 0 { next } else { i64::MAX }, "sleep");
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
    // Those in bubbles are always in the heap.
    let now = rt_nanotime();
    if (*t).index != 0 || !(*t).bubble.is_null() || (*t).when == 0 || (*t).when > now {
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
