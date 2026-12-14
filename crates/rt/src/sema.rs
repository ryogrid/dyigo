//! Semaphores and notification lists of package sync. Oracle: runtime/sema.go.

use crate::sched::{getg, lock, park, park_idle, ready, unlock, G};
use std::ptr::{addr_of_mut, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::*};

/// On the stack of the waiting goroutine.
struct Waiter {
    g: *mut G,
    /// The semaphore, or null.
    addr: *const AtomicU32,
    ticket: u32,
    next: *mut Waiter,
}

/// Waiters on semaphores by hash of the address, first come first served.
static mut TABLE: [*mut Waiter; 251] = [null_mut(); 251];

unsafe fn slot(addr: *const AtomicU32) -> *mut *mut Waiter {
    addr_of_mut!(TABLE[(addr as usize >> 3) % 251])
}
fn try_acquire(a: &AtomicU32) -> bool {
    a.try_update(SeqCst, SeqCst, |v| v.checked_sub(1)).is_ok()
}

/// `reason` is one of waitReason in overlay/runtime/sema.go.
#[no_mangle]
pub unsafe extern "C" fn rt_semacquire(addr: *const AtomicU32, lifo: bool, reason: u32) {
    let reasons = ["semacquire", "sync.Mutex.Lock", "sync.RWMutex.RLock", "sync.RWMutex.Lock", "sync.WaitGroup.Wait"];
    semacquire(addr, lifo, park, reasons[reason as usize])
}
/// For semaphores that only the current bubble uses.
#[no_mangle]
pub unsafe extern "C" fn rt_semacquire_idle(addr: *const AtomicU32) {
    semacquire(addr, false, park_idle, "sync.WaitGroup.Wait")
}
unsafe fn semacquire(addr: *const AtomicU32, lifo: bool, park: unsafe fn(&'static str), reason: &'static str) {
    lock();
    // Releases look for waiters under the lock, after adding to the semaphore.
    if try_acquire(&*addr) {
        return unlock();
    }
    let mut w = Waiter { g: getg(), addr, ticket: 0, next: null_mut() };
    let mut link = slot(addr);
    if lifo {
        w.next = *link;
    } else {
        while !(*link).is_null() {
            link = addr_of_mut!((**link).next);
        }
    }
    *link = addr_of_mut!(w);
    park(reason); // rt_semrelease acquires on our behalf
}

/// The same for an event from outside of the program: waiting for it is no deadlock.
#[no_mangle]
pub unsafe extern "C" fn rt_semacquire_external(addr: *const AtomicU32) {
    crate::sched::external(1);
    semacquire(addr, false, park, "IO wait");
    crate::sched::external(-1);
}

#[no_mangle]
pub unsafe extern "C" fn rt_semrelease(addr: *const AtomicU32) {
    lock();
    (*addr).fetch_add(1, SeqCst);
    let mut link = slot(addr);
    while !(*link).is_null() && (**link).addr != addr {
        link = addr_of_mut!((**link).next);
    }
    let w = *link;
    if !w.is_null() && try_acquire(&*addr) {
        *link = (*w).next;
        ready((*w).g);
    }
    unlock();
}

/// struct notifyList in overlay/runtime/sema.go.
#[repr(C)]
pub struct NotifyList {
    wait: AtomicU32,
    /// Ticket of the next waiter to be notified.
    notify: AtomicU32,
    lock: usize,
    head: *mut Waiter,
    tail: *mut Waiter,
}

#[no_mangle]
pub unsafe extern "C" fn rt_notify_wait(l: *mut NotifyList, ticket: u32) {
    lock();
    let l = &mut *l;
    // Notified already? Tickets may wrap around.
    if (ticket.wrapping_sub(l.notify.load(SeqCst)) as i32) < 0 {
        return unlock();
    }
    let mut w = Waiter { g: getg(), addr: null_mut(), ticket, next: null_mut() };
    let w = addr_of_mut!(w);
    if l.tail.is_null() {
        l.head = w;
    } else {
        (*l.tail).next = w;
    }
    l.tail = w;
    park_idle("sync.Cond.Wait");
}
/// Wakes a goroutine of a notification list.
unsafe fn notify(g: *mut G) {
    if !(*g).bubble.is_null() && (*g).bubble != (*getg()).bubble {
        crate::write_stderr(format!("semaphore wake of synctest goroutine {} from outside bubble\n", (*g).id).as_bytes());
        crate::fatal("semaphore wake of synctest goroutine from outside bubble");
    }
    ready(g);
}

#[no_mangle]
pub unsafe extern "C" fn rt_notify_all(l: *mut NotifyList) {
    lock();
    let mut w = (*l).head;
    (*l).head = null_mut();
    (*l).tail = null_mut();
    (*l).notify.store((*l).wait.load(SeqCst), SeqCst);
    while !w.is_null() {
        let next = (*w).next; // `w` is gone as soon as its goroutine runs
        notify((*w).g);
        w = next;
    }
    unlock();
}

#[no_mangle]
pub unsafe extern "C" fn rt_notify_one(l: *mut NotifyList) {
    lock();
    let l = &mut *l;
    let t = l.notify.load(SeqCst);
    if t != l.wait.load(SeqCst) {
        l.notify.store(t.wrapping_add(1), SeqCst);
        // If the goroutine with this ticket is not in the list yet, it will see
        // that it has been notified.
        let (mut prev, mut w) = (null_mut::<Waiter>(), l.head);
        while !w.is_null() && (*w).ticket != t {
            (prev, w) = (w, (*w).next);
        }
        if !w.is_null() {
            let next = (*w).next;
            if prev.is_null() { l.head = next } else { (*prev).next = next }
            if next.is_null() {
                l.tail = prev;
            }
            notify((*w).g);
        }
    }
    unlock();
}
