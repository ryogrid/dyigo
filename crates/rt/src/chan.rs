//! Channels and select under the runtime lock. Oracle: runtime/chan.go, select.go.

use crate::bubble::Bubble;
use crate::gc::{alloc_raw, random};
use crate::plain_error;
use crate::sched::{getg, lock, park, park_idle, ready, unlock, G};
use crate::timer::{self, Timer};
use crate::types::Type;
use std::ptr::{copy_nonoverlapping, null_mut, write_bytes};

#[repr(C)]
pub struct Chan {
    count: i64,
    cap: i64,
    size: usize,
    buf: *mut u8,
    recvx: i64,
    sendx: i64,
    closed: bool,
    recvq: Queue,
    sendq: Queue,
    /// Set for channels of package time's timers.
    pub timer: *mut Timer,
    /// The bubble that made it. Only goroutines in there may use it.
    bubble: *mut Bubble,
}
#[derive(Clone, Copy)]
struct Queue {
    head: *mut Waiter,
    tail: *mut Waiter,
}
/// A goroutine waiting on a channel. Lives on the waiter's stack.
pub struct Waiter {
    g: *mut G,
    elem: *mut u8,
    next: *mut Waiter,
    prev: *mut Waiter,
    case: usize,
    /// Shared by all cases of one select; set by whoever wakes the goroutine.
    result: *mut WaitResult,
}
struct WaitResult {
    done: bool,
    case: usize,
    ok: bool,
}

impl Queue {
    unsafe fn push(&mut self, w: *mut Waiter) {
        (*w).next = null_mut();
        (*w).prev = self.tail;
        if self.tail.is_null() {
            self.head = w;
        } else {
            (*self.tail).next = w;
        }
        self.tail = w;
    }
    unsafe fn remove(&mut self, w: *mut Waiter) {
        if (*w).prev.is_null() { self.head = (*w).next } else { (*(*w).prev).next = (*w).next }
        if (*w).next.is_null() { self.tail = (*w).prev } else { (*(*w).next).prev = (*w).prev }
    }
    /// Removes the first waiter whose select has not been decided yet.
    unsafe fn pop(&mut self) -> *mut Waiter {
        loop {
            let w = self.head;
            if w.is_null() {
                return w;
            }
            self.remove(w);
            (*w).next = w; // marks "dequeued"
            if !(*(*w).result).done {
                return w;
            }
        }
    }
}

unsafe fn wake(w: *mut Waiter, ok: bool) {
    let r = (*w).result;
    *r = WaitResult { done: true, case: (*w).case, ok };
    ready((*w).g);
}

#[no_mangle]
pub unsafe extern "C" fn rt_makechan(elem: *const Type, n: i64) -> *mut Chan {
    let size = (*elem).size;
    if n < 0 || (n as usize).checked_mul(size.max(1)).is_none_or(|b| b > 1 << 47) {
        plain_error("makechan: size out of range");
    }
    let buf = alloc_raw(n as usize * size, (*elem).noscan());
    let c: *mut Chan = alloc_raw(size_of::<Chan>(), false).cast();
    (*c).cap = n;
    (*c).size = size;
    (*c).buf = buf;
    (*c).bubble = (*getg()).bubble;
    c
}

unsafe fn check_bubble(c: *const Chan, operation: &str) {
    if !c.is_null() && !(*c).bubble.is_null() && (*c).bubble != (*getg()).bubble {
        crate::fatal(&format!("{operation} synctest channel from outside bubble"));
    }
}

/// Attempts a send; the lock is held. `None` means it would block.
unsafe fn try_send(c: *mut Chan, v: *const u8) -> Option<()> {
    let ch = &mut *c;
    if ch.closed {
        unlock();
        plain_error("send on closed channel");
    }
    let w = ch.recvq.pop();
    if !w.is_null() {
        if !(*w).elem.is_null() {
            copy_nonoverlapping(v, (*w).elem, ch.size);
        }
        wake(w, true);
        return Some(());
    }
    if ch.count < ch.cap {
        copy_nonoverlapping(v, ch.buf.add(ch.sendx as usize * ch.size), ch.size);
        ch.sendx = (ch.sendx + 1) % ch.cap;
        ch.count += 1;
        return Some(());
    }
    None
}

/// Attempts a receive into `out` (may be null); returns the comma-ok value.
unsafe fn try_recv(c: *mut Chan, out: *mut u8) -> Option<bool> {
    let ch = &mut *c;
    if ch.count > 0 {
        let slot = ch.buf.add(ch.recvx as usize * ch.size);
        if !out.is_null() {
            copy_nonoverlapping(slot, out, ch.size);
        }
        write_bytes(slot, 0, ch.size);
        ch.recvx = (ch.recvx + 1) % ch.cap;
        ch.count -= 1;
        let w = ch.sendq.pop();
        if !w.is_null() {
            copy_nonoverlapping((*w).elem, ch.buf.add(ch.sendx as usize * ch.size), ch.size);
            ch.sendx = (ch.sendx + 1) % ch.cap;
            ch.count += 1;
            wake(w, true);
        }
        return Some(true);
    }
    let w = ch.sendq.pop();
    if !w.is_null() {
        if !out.is_null() {
            copy_nonoverlapping((*w).elem, out, ch.size);
        }
        wake(w, true);
        return Some(true);
    }
    if ch.closed {
        if !out.is_null() {
            write_bytes(out, 0, ch.size);
        }
        return Some(false);
    }
    None
}

#[repr(C)]
pub struct Case {
    pub ch: *mut Chan,
    elem: *mut u8,
    pub send: u64,
}

/// Returns the index of the chosen case, or -1 for default; `ok` receives the
/// comma-ok value.
#[no_mangle]
pub unsafe extern "C" fn rt_select(cases: *const Case, n: i64, block: bool, ok: *mut bool) -> i64 {
    let n = n as usize;
    let case = |i: usize| &*cases.add(i);
    for i in 0..n {
        let op = if n > 1 { "select on" } else if case(i).send != 0 { "send on" } else { "receive on" };
        check_bubble(case(i).ch, op);
        timer::run_channel_timer(case(i));
    }
    lock();
    // Start at a random case and step by a random stride coprime to n.
    let gcd = |mut a: usize, mut b: usize| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let (start, mut step) = (random() as usize % n.max(1), 1 + random() as usize % n.max(1));
    while n > 0 && gcd(step, n) != 1 {
        step = step % n + 1;
    }
    for k in 0..n {
        let i = (start + k * step) % n;
        let c = case(i);
        if c.ch.is_null() {
            continue;
        }
        let r = if c.send != 0 { try_send(c.ch, c.elem).map(|_| true) } else { try_recv(c.ch, c.elem) };
        if let Some(r) = r {
            unlock();
            *ok = r;
            return i as i64;
        }
    }
    if !block {
        unlock();
        return -1;
    }
    let mut result = WaitResult { done: false, case: 0, ok: false };
    let result: *mut WaitResult = &mut result;
    if n == 1 {
        let mut w = waiter(case(0), 0, result);
        wait(cases, &mut w, 1, result, ok)
    } else {
        // Holds only stack and channel pointers that are also in `cases`.
        let mut ws: Vec<Waiter> = (0..n).map(|i| waiter(case(i), i, result)).collect();
        let r = wait(cases, ws.as_mut_ptr(), n, result, ok);
        drop(ws);
        r
    }
}
unsafe fn waiter(c: &Case, i: usize, result: *mut WaitResult) -> Waiter {
    Waiter { g: getg(), elem: c.elem, next: null_mut(), prev: null_mut(), case: i, result }
}
unsafe fn wait(cases: *const Case, ws: *mut Waiter, n: usize, result: *mut WaitResult, ok: *mut bool) -> i64 {
    let queue = |i: usize| {
        let c = &*cases.add(i);
        if c.ch.is_null() {
            None
        } else if c.send != 0 {
            Some(&mut (*c.ch).sendq)
        } else {
            Some(&mut (*c.ch).recvq)
        }
    };
    for i in 0..n {
        if let Some(q) = queue(i) {
            q.push(ws.add(i));
        }
    }
    for i in 0..n {
        timer::block(&*cases.add(i), 1);
    }
    let reason = match n {
        0 => "select (no cases)",
        1 => match ((*cases).send != 0, (*cases).ch.is_null()) {
            (true, false) => "chan send",
            (true, true) => "chan send (nil chan)",
            (false, false) => "chan receive",
            (false, true) => "chan receive (nil chan)",
        },
        _ => "select",
    };
    if (0..n).map(|i| (*cases.add(i)).ch).all(|c| c.is_null() || !(*c).bubble.is_null()) {
        park_idle(reason);
    } else {
        park(reason);
    }
    lock();
    for i in 0..n {
        timer::block(&*cases.add(i), -1);
        let w = ws.add(i);
        if let Some(q) = queue(i) {
            if (*w).next != w {
                q.remove(w);
            }
        }
    }
    unlock();
    let r = std::ptr::read_volatile(result);
    let c = &*cases.add(r.case);
    if c.send != 0 && !r.ok {
        plain_error("send on closed channel");
    }
    *ok = r.ok;
    r.case as i64
}

#[no_mangle]
pub unsafe extern "C" fn rt_send(c: *mut Chan, v: *mut u8) {
    let mut ok = false;
    rt_select(&Case { ch: c, elem: v, send: 1 }, 1, true, &mut ok);
}
#[no_mangle]
pub unsafe extern "C" fn rt_recv(c: *mut Chan, out: *mut u8) -> bool {
    let mut ok = false;
    rt_select(&Case { ch: c, elem: out, send: 0 }, 1, true, &mut ok);
    ok
}
#[no_mangle]
pub unsafe extern "C" fn rt_close(c: *mut Chan) {
    if c.is_null() {
        plain_error("close of nil channel");
    }
    check_bubble(c, "close of");
    lock();
    if (*c).closed {
        unlock();
        plain_error("close of closed channel");
    }
    (*c).closed = true;
    loop {
        let w = (*c).recvq.pop();
        if w.is_null() {
            break;
        }
        if !(*w).elem.is_null() {
            write_bytes((*w).elem, 0, (*c).size);
        }
        wake(w, false);
    }
    loop {
        let w = (*c).sendq.pop();
        if w.is_null() {
            break;
        }
        wake(w, false);
    }
    unlock();
}
#[no_mangle]
pub unsafe extern "C" fn rt_chanlen(c: *const Chan) -> i64 {
    // The buffer of a timer's channel is an implementation detail.
    if c.is_null() || !(*c).timer.is_null() { 0 } else { std::ptr::read_volatile(&(*c).count) }
}
#[no_mangle]
pub unsafe extern "C" fn rt_chancap(c: *const Chan) -> i64 {
    if c.is_null() || !(*c).timer.is_null() { 0 } else { (*c).cap }
}
/// Drops a value sent by a timer that has been stopped; the lock is held.
pub unsafe fn drain(c: *mut Chan) -> bool {
    let any = (*c).count > 0;
    while try_recv(c, null_mut()) == Some(true) {}
    any
}
