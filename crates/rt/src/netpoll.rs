//! Waiting for the network with epoll. Oracle: netpoll_epoll.go, and the functions of netpoll.go that
//! it calls, which are in Rust as they run on threads without a P.

use crate::runtime2::{GList, G};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering::*};

/// First part of type pollDesc in netpoll.go. In memory that is never freed.
#[repr(C)]
struct PollDesc {
    link: *mut PollDesc,
    fd: usize,
    /// Protects against stale events.
    fdseq: AtomicUsize,
    atomic_info: AtomicU32,
    /// pdReady, pdWait, a goroutine waiting for reading (writing), or pdNil.
    rg: AtomicUsize,
    wg: AtomicUsize,
}
const pdNil: usize = 0;
const pdReady: usize = 1;
const pdWait: usize = 2;
const pollEventErr: u32 = 1 << 1;
const pollFDSeq: u32 = 5;
const pollFDSeqMask: u32 = (1 << 20) - 1;
// tagptr_64bit.go
const tagBits: u32 = 64 - 49 + tagAlignBits;
const tagAlignBits: u32 = 9;

static EPFD: AtomicI32 = AtomicI32::new(-1);
static mut EVENTFD: i32 = -1;
/// netpollWaiters of netpoll.go: goroutines parked until an event.
static mut WAITERS: *const AtomicI32 = std::ptr::null();
/// Avoids duplicate calls of netpollBreak.
static WAKE_SIG: AtomicBool = AtomicBool::new(false);

#[no_mangle]
pub unsafe extern "C" fn rt_netpoll_init(epfd: i32, eventfd: usize, waiters: *const AtomicI32, fdseq: usize) {
    if fdseq != std::mem::offset_of!(PollDesc, fdseq) {
        crate::fatal("netpoll: pollDesc differs");
    }
    (EVENTFD, WAITERS) = (eventfd as i32, waiters);
    EPFD.store(epfd, SeqCst);
}
pub fn inited() -> bool {
    EPFD.load(SeqCst) >= 0
}
pub unsafe fn any_waiters() -> bool {
    (*WAITERS).load(SeqCst) > 0
}
pub unsafe fn adjust_waiters(delta: i32) {
    if delta != 0 {
        (*WAITERS).fetch_add(delta, SeqCst);
    }
}

/// Interrupts an epoll_wait.
pub unsafe fn netpoll_break() {
    // Failing to write because the counter is full does not matter.
    if inited() && !WAKE_SIG.swap(true, SeqCst) {
        while libc::eventfd_write(EVENTFD, 1) < 0 && *libc::__errno_location() == libc::EINTR {}
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_netpoll_break() {
    netpoll_break()
}

/// Checks for ready network connections. Returns the list of goroutines that become runnable and a
/// delta for `adjust_waiters`. delay < 0: blocks indefinitely, 0: does not block, else blocks for up
/// to that many ns.
pub unsafe fn netpoll(delay: i64) -> (GList, i32) {
    let mut run = GList::new();
    let ms = match delay {
        i64::MIN..=-1 => -1,
        0 => 0,
        1..1_000_000 => 1,
        // An arbitrary cap on how long to wait for a timer: 1e9 ms == ~11.5 days.
        _ => (delay / 1_000_000).min(1_000_000_000) as i32,
    };
    let mut events: [libc::epoll_event; 128] = std::mem::zeroed();
    let n = loop {
        let n = libc::epoll_wait(EPFD.load(SeqCst), events.as_mut_ptr(), events.len() as i32, ms);
        if n >= 0 {
            break n;
        }
        if *libc::__errno_location() != libc::EINTR {
            crate::fatal("runtime: netpoll failed");
        }
        // If a timed sleep was interrupted, just return to recalculate how long we should sleep now.
        if ms > 0 {
            return (run, 0);
        }
    };
    let mut delta = 0;
    for e in &events[..n as usize] {
        let (ev, data) = (e.events, e.u64);
        let pd = ((data as i64) >> tagBits << tagAlignBits) as *const PollDesc;
        let tag = data as usize & ((1 << tagBits) - 1);
        if ev == 0 {
            continue;
        }
        if pd.is_null() {
            // netpollBreak could be picked up by a nonblocking poll. Only clear the byte if blocking.
            if delay != 0 {
                let mut v = 0;
                libc::eventfd_read(EVENTFD, &mut v);
                WAKE_SIG.store(false, SeqCst);
            }
            continue;
        }
        let pd = &*pd;
        let any = |bits: i32| ev & bits as u32 != 0;
        let read = any(libc::EPOLLIN | libc::EPOLLRDHUP | libc::EPOLLHUP | libc::EPOLLERR);
        let write = any(libc::EPOLLOUT | libc::EPOLLHUP | libc::EPOLLERR);
        if (read || write) && pd.fdseq.load(SeqCst) == tag {
            pd.set_event_err(ev == libc::EPOLLERR as u32, tag as u32 & pollFDSeqMask);
            for (wanted, gpp) in [(read, &pd.rg), (write, &pd.wg)] {
                let gp = if wanted { unblock(gpp, &mut delta) } else { null_mut() };
                if !gp.is_null() {
                    run.push(gp);
                }
            }
        }
    }
    (run, delta)
}
impl PollDesc {
    fn set_event_err(&self, b: bool, seq: u32) {
        let mut x = self.atomic_info.load(SeqCst);
        while (seq == 0 || x >> pollFDSeq & pollFDSeqMask == seq) && (x & pollEventErr != 0) != b {
            match self.atomic_info.compare_exchange(x, x ^ pollEventErr, SeqCst, SeqCst) {
                Ok(_) => return,
                Err(now) => x = now,
            }
        }
    }
}
/// Oracle: netpollunblock, with ioready.
fn unblock(gpp: &AtomicUsize, delta: &mut i32) -> *mut G {
    match gpp.swap(pdReady, SeqCst) {
        pdReady | pdNil | pdWait => null_mut(),
        gp => {
            *delta -= 1;
            gp as *mut G
        }
    }
}
/// For the tests of package runtime.
#[no_mangle]
pub unsafe extern "C" fn rt_netpoll_test(delay: i64) {
    netpoll(delay);
}
