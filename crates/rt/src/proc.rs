//! The scheduler, a port of proc.go. See there for the reasons behind the order of operations.
//!
//! Functions marked "on g0" run on the stack of the scheduler. Others run on the stack of a
//! goroutine, too, where they are not interrupted: goroutines are preempted only by generated code.

use crate::asm::*;
use crate::gc;
use crate::lock::*;
use crate::netpoll::{self, netpoll};
use crate::os::rt_nanotime as nanotime;
use crate::runtime2::*;
use crate::stack;
use crate::types::Slice;
use crate::{program, Code};
use std::ptr::{addr_of, addr_of_mut, null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

#[no_mangle]
static mut rt_sched: Schedt = Schedt {
    lock: Mutex::new(), gcwaiting: AtomicBool::new(false), npidle: AtomicI32::new(0), nmspinning: AtomicI32::new(0), runq: GQueue::new(),
    totaltime: 0, procresizetime: 0, go: [0; GO_SCHED],
    goidgen: AtomicU64::new(0), lastpoll: AtomicI64::new(0), poll_until: AtomicI64::new(0), polling_net: AtomicI32::new(0),
    midle: null_mut(), nmidle: 0, nmidlelocked: 0, mnext: 0, maxmcount: 10000, nmsys: 0, nmfreed: 0,
    ngsys: AtomicI32::new(0), pidle: AtomicPtr::new(null_mut()), needspinning: AtomicU32::new(0),
    disable_user: false, disabled: GQueue::new(), goroutines_created: 0, ngsyscall_no_p: AtomicI32::new(0),
    gfree_lock: Mutex::new(), gfree: GList::new(),
    gfree_clean: GList::new(), gfree_busy: 0, freem: null_mut(), stopwait: 0, stopnote: Note::new(),
    safe_point_fn: null(), safe_point_wait: 0, safe_point_note: Note::new(),
    sysmonwait: AtomicBool::new(false), sysmonnote: Note::new(), custom_gomaxprocs: false,
};
pub fn sched() -> &'static mut Schedt {
    unsafe { &mut *addr_of_mut!(rt_sched) }
}
fn hooks() -> &'static crate::Hooks {
    &program().hooks
}

unsafe fn throw(msg: &str) -> ! {
    crate::fatal(msg)
}
unsafe fn getm() -> *mut M {
    (*getg()).m
}

// ---- all goroutines

/// The structures of all goroutines, which are never freed.
static mut ALLGS: *mut G = null_mut();
static ALLGLEN: AtomicUsize = AtomicUsize::new(0);
static ALLGLOCK: Mutex = Mutex::new();
/// allgs of the Go part: pointers to them.
#[no_mangle]
static mut rt_allgs: Slice = Slice { ptr: null_mut(), len: 0, cap: 0 };
#[no_mangle]
static rt_gsize: usize = size_of::<G>();

pub fn allglen() -> usize {
    ALLGLEN.load(Acquire)
}
pub unsafe fn allg(i: usize) -> *mut G {
    ALLGS.add(i)
}
pub unsafe fn for_each_g(mut f: impl FnMut(*mut G)) {
    (0..allglen()).for_each(|i| f(allg(i)));
}

pub fn readgstatus(gp: *const G) -> u32 {
    unsafe { (*gp).atomicstatus.load(SeqCst) }
}
unsafe fn dumpgstatus(gp: *const G) {
    let g = getg();
    let text = format!(
        "runtime:   gp: gp={gp:p}, goid={}, gp->atomicstatus={}\nruntime: getg:  g={g:p}, goid={},  g->atomicstatus={}\n",
        (*gp).goid, readgstatus(gp), (*g).goid, readgstatus(g)
    );
    crate::write_stderr(text.as_bytes());
}
/// Changes the status. Waits while somebody else has the bit Gscan set.
pub unsafe fn casgstatus(gp: *mut G, old: u32, new: u32) {
    let mut i = 0;
    while (*gp).atomicstatus.compare_exchange(old, new, SeqCst, SeqCst).is_err() {
        let now = readgstatus(gp);
        if now & !Gscan != old {
            dumpgstatus(gp);
            throw(&format!("casgstatus: oldval={old} newval={new} but is {now}"));
        }
        i += 1;
        if i % 10 == 0 {
            libc::sched_yield();
        }
        std::hint::spin_loop();
    }
    if !(*gp).bubble.is_null() {
        (program().hooks.bubble_status)((*gp).bubble, gp, old, new);
    }
    if matches!(old, Grunning | Gsyscall) && !matches!(new, Grunning | Gsyscall) {
        // Track some of the goroutines that stop running.
        (*gp).tracking |= (*gp).tracking_seq % TRACKING_PERIOD == 0 || rt_always_track.load(Relaxed);
        (*gp).tracking_seq = (*gp).tracking_seq.wrapping_add(1);
    }
    if (*gp).tracking {
        track(gp, old, new);
    }
}
/// casgstatusAlwaysTrack, for tests.
#[no_mangle]
static rt_always_track: AtomicBool = AtomicBool::new(false);
/// gTrackingPeriod
const TRACKING_PERIOD: u8 = 8;
/// Time that goroutines have spent blocked on a sync.Mutex or sync.RWMutex.
#[no_mangle]
pub(crate) static rt_mutex_wait_time: AtomicI64 = AtomicI64::new(0);
/// Measures how long goroutines were runnable, and how long they waited for locks. Oracle: the end of
/// casgstatus.
unsafe fn track(gp: *mut G, old: u32, new: u32) {
    let (now, for_mutex) = (nanotime(), WAIT_MUTEX.contains(&(*gp).waitreason));
    let since = now - (*gp).tracking_stamp;
    match old {
        Grunnable => (*gp).runnable_time += since,
        Gwaiting if for_mutex && (*gp).tracking_stamp != 0 => drop(rt_mutex_wait_time.fetch_add(since * TRACKING_PERIOD as i64, SeqCst)),
        _ => {}
    }
    (*gp).tracking_stamp = 0;
    match new {
        Gwaiting if for_mutex => (*gp).tracking_stamp = now,
        Grunnable => (*gp).tracking_stamp = now,
        Grunning => {
            (*gp).tracking = false;
            (hooks().time_to_run)(std::mem::take(&mut (*gp).runnable_time));
        }
        _ => {}
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_casgstatus(gp: *mut G, old: u32, new: u32) {
    casgstatus(gp, old, new)
}

impl GList {
    pub const fn new() -> GList {
        GList { head: null_mut(), size: 0 }
    }
    pub unsafe fn push(&mut self, gp: *mut G) {
        (*gp).schedlink = self.head;
        self.head = gp;
        self.size += 1;
    }
    pub unsafe fn pop(&mut self) -> *mut G {
        let gp = self.head;
        if !gp.is_null() {
            self.head = (*gp).schedlink;
            self.size -= 1;
        }
        gp
    }
}
impl GQueue {
    pub const fn new() -> GQueue {
        GQueue { head: null_mut(), tail: null_mut(), size: 0 }
    }
    fn empty(&self) -> bool {
        self.head.is_null()
    }
    unsafe fn push(&mut self, gp: *mut G) {
        (*gp).schedlink = self.head;
        self.head = gp;
        if self.tail.is_null() {
            self.tail = gp;
        }
        self.size += 1;
    }
    unsafe fn push_back(&mut self, gp: *mut G) {
        (*gp).schedlink = null_mut();
        if self.tail.is_null() {
            self.head = gp;
        } else {
            (*self.tail).schedlink = gp;
        }
        self.tail = gp;
        self.size += 1;
    }
    unsafe fn push_back_all(&mut self, q: GQueue) {
        if q.tail.is_null() {
            return;
        }
        (*q.tail).schedlink = null_mut();
        if self.tail.is_null() {
            self.head = q.head;
        } else {
            (*self.tail).schedlink = q.head;
        }
        self.tail = q.tail;
        self.size += q.size;
    }
    unsafe fn pop(&mut self) -> *mut G {
        let gp = self.head;
        if !gp.is_null() {
            self.head = (*gp).schedlink;
            if self.head.is_null() {
                self.tail = null_mut();
            }
            self.size -= 1;
        }
        gp
    }
}

// ---- processors

#[no_mangle]
static rt_gomaxprocs_now: AtomicI32 = AtomicI32::new(0);
/// allp of the Go part: the processors with numbers below GOMAXPROCS, and up to its capacity those
/// used before.
#[no_mangle]
static mut rt_allp: Slice = Slice { ptr: null_mut(), len: 0, cap: 0 };
/// For those who do not have the world stopped: keeps GOMAXPROCS from changing.
static ALLPLOCK: Mutex = Mutex::new();
const MAX_PROCS: usize = 1 << 16;
/// One bit for each processor: is it idle, and may it have timers?
static IDLEP_MASK: PMask = PMask([const { AtomicU32::new(0) }; MAX_PROCS / 32]);
static TIMERP_MASK: PMask = PMask([const { AtomicU32::new(0) }; MAX_PROCS / 32]);
static mut NEWPROCS: i32 = 0;

struct PMask([AtomicU32; MAX_PROCS / 32]);
impl PMask {
    fn read(&self, id: usize) -> bool {
        self.0[id / 32].load(SeqCst) & 1 << (id % 32) != 0
    }
    fn set(&self, id: i32) {
        self.0[id as usize / 32].fetch_or(1 << (id % 32), SeqCst);
    }
    fn clear(&self, id: i32) {
        self.0[id as usize / 32].fetch_and(!(1 << (id % 32)), SeqCst);
    }
}

fn gomaxprocs() -> i32 {
    rt_gomaxprocs_now.load(SeqCst)
}
unsafe fn allp(i: usize) -> *mut P {
    *rt_allp.ptr.cast::<*mut P>().add(i)
}
/// All processors, also those that are not in use at present.
pub unsafe fn each_p() -> impl Iterator<Item = *mut P> {
    (0..rt_allp.cap as usize).map(|i| allp(i))
}
unsafe fn active_ps() -> impl Iterator<Item = *mut P> {
    (0..gomaxprocs() as usize).map(|i| allp(i))
}
unsafe fn status(pp: *const P) -> u32 {
    (*pp).status.load(SeqCst)
}

// ---- threads

#[no_mangle]
static mut rt_allm: *mut M = null_mut();
static MAINSTARTED: AtomicBool = AtomicBool::new(false);
static mut M0: *mut M = null_mut();
static mut INIT_SIGMASK: libc::sigset_t = unsafe { std::mem::zeroed() };

/// With `sched.lock` held or the world stopped.
pub unsafe fn allm() -> *mut M {
    rt_allm
}
/// Number of threads, in use or waiting.
unsafe fn mcount() -> i32 {
    (sched().mnext - sched().nmfreed) as i32
}

unsafe fn checkmcount() {
    if mcount() > sched().maxmcount {
        crate::write_stderr(format!("runtime: program exceeds {}-thread limit\n", sched().maxmcount).as_bytes());
        throw("thread exhaustion");
    }
}
unsafe fn m_reserve_id() -> i64 {
    let id = sched().mnext;
    sched().mnext += 1;
    checkmcount();
    id
}

/// Makes an M with its g0. `id` is -1 or reserved.
unsafe fn allocm(f: Option<unsafe extern "C" fn()>, id: i64) -> *mut M {
    lock(&sched().lock);
    // Structures of threads that have ended are used again.
    let mut link = addr_of_mut!(sched().freem);
    while !(*link).is_null() && !(**link).free.load(Acquire) {
        link = addr_of_mut!((**link).schedlink);
    }
    let mut mp = *link;
    if !mp.is_null() {
        *link = (*mp).schedlink;
    }
    unlock(&sched().lock);
    if mp.is_null() {
        mp = Box::into_raw(Box::new(std::mem::zeroed()));
    } else {
        std::ptr::write_bytes(mp, 0, 1);
    }
    (*mp).mstartfn = f;
    (*mp).g0 = addr_of_mut!((*mp).g0_storage);
    (*(*mp).g0).m = mp;
    (*mp).cheaprand = gc::random() as u32;
    (*mp).cheaprand64 = gc::random();
    lock(&sched().lock);
    (*mp).id = if id >= 0 { id } else { m_reserve_id() };
    (*mp).alllink = rt_allm;
    rt_allm = mp;
    unlock(&sched().lock);
    mp
}

/// State of the thread itself.
pub unsafe fn minit(mp: *mut M) {
    crate::signal::minit(mp);
    (*mp).thread = libc::pthread_self();
    (*mp).procid = libc::gettid();
    (*mp).guard = guard_address();
    libc::pthread_sigmask(libc::SIG_SETMASK, &(*mp).sigmask, null_mut());
}
pub unsafe fn unminit(mp: *mut M) {
    while (*mp).guard_lock.swap(true, Acquire) {
        std::hint::spin_loop();
    }
    (*mp).guard = null_mut();
    (*mp).guard_lock.store(false, Release);
    crate::signal::unminit(mp);
}
/// The stack of the current thread becomes that of g0.
pub unsafe fn set_g0_stack(mp: *mut M) {
    let mut attr = std::mem::zeroed();
    libc::pthread_getattr_np(libc::pthread_self(), &mut attr);
    let (mut lo, mut size) = (null_mut(), 0);
    libc::pthread_attr_getstack(&attr, &mut lo, &mut size);
    libc::pthread_attr_destroy(&mut attr);
    let g0 = (*mp).g0;
    (*g0).stack = Stack { lo: lo as usize, hi: lo as usize + size };
    // Functions that do not check need some room, and the stack of the first thread may be unlimited.
    (*g0).stackguard0 = lo as usize + (size / 4).min(256 << 10);
}

extern "C" fn thread_main(arg: *mut libc::c_void) -> *mut libc::c_void {
    unsafe {
        let mp: *mut M = arg.cast();
        set_g0_stack(mp);
        setg((*mp).g0);
        minit(mp);
        rt_mstart((*mp).g0, addr_of_mut!((*mp).base));
        mexit(mp);
        null_mut()
    }
}
/// On g0.
pub unsafe extern "C" fn mstart1() -> ! {
    let mp = getm();
    if let Some(f) = (*mp).mstartfn {
        f();
    }
    if mp != M0 {
        acquirep((*mp).nextp);
        (*mp).nextp = null_mut();
    }
    schedule()
}
/// The goroutine that was locked to the thread has ended, so the thread does, too.
unsafe fn mexit(mp: *mut M) {
    if mp == M0 {
        // The first thread must not end.
        handoffp(releasep());
        lock(&sched().lock);
        sched().nmfreed += 1;
        checkdead();
        unlock(&sched().lock);
        m_park();
        throw("locked m0 woke up");
    }
    let mut all = std::mem::zeroed();
    libc::sigfillset(&mut all);
    libc::pthread_sigmask(libc::SIG_BLOCK, &all, null_mut());
    crate::cpuprof::stop_thread(mp);
    unminit(mp);
    lock(&sched().lock);
    let mut link = addr_of_mut!(rt_allm);
    while *link != mp {
        link = addr_of_mut!((**link).alllink);
    }
    *link = (*mp).alllink;
    (*mp).schedlink = sched().freem;
    sched().freem = mp;
    unlock(&sched().lock);
    handoffp(releasep());
    lock(&sched().lock);
    sched().nmfreed += 1;
    checkdead();
    unlock(&sched().lock);
    setg(null_mut());
    (*mp).free.store(true, Release);
}

/// Locked while threads are created, and by package syscall around exec.
static EXECLOCK: AtomicU32 = AtomicU32::new(0);

unsafe fn newm1(mp: *mut M) {
    let mut attr = std::mem::zeroed();
    libc::pthread_attr_init(&mut attr);
    libc::pthread_attr_setdetachstate(&mut attr, libc::PTHREAD_CREATE_DETACHED);
    let (mut all, mut old): (libc::sigset_t, libc::sigset_t) = std::mem::zeroed();
    libc::sigfillset(&mut all);
    while EXECLOCK.compare_exchange(0, 1, Acquire, Relaxed).is_err() {
        libc::sched_yield();
    }
    // The new thread handles signals when it has a stack for that.
    libc::pthread_sigmask(libc::SIG_SETMASK, &all, &mut old);
    let (mut t, mut tries) = (0, 0);
    let error = loop {
        match libc::pthread_create(&mut t, &attr, thread_main, mp.cast()) {
            libc::EAGAIN if tries < 100 => {
                tries += 1;
                libc::usleep(1000);
            }
            e => break e,
        }
    };
    libc::pthread_sigmask(libc::SIG_SETMASK, &old, null_mut());
    EXECLOCK.store(0, Release);
    libc::pthread_attr_destroy(&mut attr);
    if error != 0 {
        let text = format!("runtime: failed to create new OS thread (have {} already; errno={error})\n", mcount());
        crate::write_stderr(text.as_bytes());
        if error == libc::EAGAIN {
            crate::write_stderr(b"runtime: may need to increase max user processes (ulimit -u)\n");
        }
        throw("newosproc");
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_before_exec() {
    while EXECLOCK.compare_exchange(0, 1, Acquire, Relaxed).is_err() {
        rt_usleep(10);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_after_exec() {
    EXECLOCK.store(0, Release);
}
use crate::os::rt_usleep;

/// Starts a thread that runs `f` and then, with the processor `pp`, the scheduler.
unsafe fn newm(f: Option<unsafe extern "C" fn()>, pp: *mut P, id: i64) {
    let mp0 = getm();
    (*mp0).locks += 1;
    let mp = allocm(f, id);
    (*mp).nextp = pp;
    (*mp).sigmask = INIT_SIGMASK;
    if (*mp0).locked_ext != 0 || (*mp0).incgo {
        // This thread may have state of its own, which new ones would inherit.
        lock(&NEWM_LOCK);
        (*mp).schedlink = NEWM_LIST;
        NEWM_LIST = mp;
        if NEWM_WAITING {
            NEWM_WAITING = false;
            notewakeup(addr_of!(NEWM_WAKE));
        }
        unlock(&NEWM_LOCK);
    } else {
        newm1(mp);
    }
    releasem(mp0);
}
/// For threads to be created by the template thread. Oracle: newmHandoff.
static NEWM_LOCK: Mutex = Mutex::new();
static mut NEWM_LIST: *mut M = null_mut();
static mut NEWM_WAITING: bool = false;
static mut NEWM_WAKE: Note = Note::new();
static HAVE_TEMPLATE: AtomicBool = AtomicBool::new(false);

#[no_mangle]
pub unsafe extern "C" fn rt_start_template_thread() {
    let mp = getm();
    (*mp).locks += 1;
    if !HAVE_TEMPLATE.swap(true, SeqCst) {
        newm(Some(template_thread), null_mut(), -1);
    }
    releasem(mp);
}
unsafe extern "C" fn template_thread() {
    lock(&sched().lock);
    sched().nmsys += 1;
    checkdead();
    unlock(&sched().lock);
    loop {
        lock(&NEWM_LOCK);
        while !NEWM_LIST.is_null() {
            let mut mp = std::mem::replace(&mut *addr_of_mut!(NEWM_LIST), null_mut());
            unlock(&NEWM_LOCK);
            while !mp.is_null() {
                let next = (*mp).schedlink;
                (*mp).schedlink = null_mut();
                newm1(mp);
                mp = next;
            }
            lock(&NEWM_LOCK);
        }
        NEWM_WAITING = true;
        noteclear(addr_of!(NEWM_WAKE));
        unlock(&NEWM_LOCK);
        notesleep(addr_of!(NEWM_WAKE));
    }
}

pub unsafe fn releasem(mp: *mut M) {
    (*mp).locks -= 1;
    if (*mp).locks == 0 && (*getg()).preempt {
        stack::request(getg());
    }
}

unsafe fn m_park() {
    let mp = getm();
    notesleep(&(*mp).park);
    noteclear(&(*mp).park);
}
/// Stops the current M until there is work. Returns with a processor. On g0.
unsafe fn stopm() {
    let mp = getm();
    if (*mp).locks != 0 || !(*mp).p.is_null() || (*mp).spinning {
        throw("stopm holding locks or p, or spinning");
    }
    lock(&sched().lock);
    mput(mp);
    unlock(&sched().lock);
    m_park();
    acquirep((*mp).nextp);
    (*mp).nextp = null_mut();
}
unsafe extern "C" fn mspinning() {
    (*getm()).spinning = true;
}

/// Schedules some M to run `pp`, or an idle one if that is null. With `spinning`, the caller has
/// incremented `nmspinning`.
unsafe fn startm(mut pp: *mut P, spinning: bool, lockheld: bool) {
    let mp = getm();
    (*mp).locks += 1;
    if !lockheld {
        lock(&sched().lock);
    }
    if pp.is_null() {
        pp = pidleget(0).0;
        if pp.is_null() {
            if !lockheld {
                unlock(&sched().lock);
            }
            return releasem(mp);
        }
    }
    let nmp = mget();
    if nmp.is_null() {
        // The number of the new M is reserved, so that checkdead knows of it.
        let id = m_reserve_id();
        unlock(&sched().lock);
        newm(if spinning { Some(mspinning) } else { None }, pp, id);
        if lockheld {
            lock(&sched().lock);
        }
        return releasem(mp);
    }
    if !lockheld {
        unlock(&sched().lock);
    }
    if (*nmp).spinning || !(*nmp).nextp.is_null() || spinning && !runqempty(pp) {
        throw("startm: m is spinning or has p, or p has runnable gs");
    }
    (*nmp).spinning = spinning;
    (*nmp).nextp = pp;
    notewakeup(&(*nmp).park);
    releasem(mp);
}

/// Hands off a processor of an M that blocks.
unsafe fn handoffp(pp: *mut P) {
    let s = sched();
    if !runqempty(pp) || s.runq.size != 0 {
        return startm(pp, false, false);
    }
    // If it has GC work, start it straight away.
    if gc::blacken_enabled() && (hooks().should_schedule_worker)(pp) {
        return startm(pp, false, false);
    }
    // No local work. Is there somebody who looks for work, or an idle processor?
    if s.nmspinning.load(SeqCst) + s.npidle.load(SeqCst) == 0 && s.nmspinning.compare_exchange(0, 1, SeqCst, SeqCst).is_ok() {
        s.needspinning.store(0, SeqCst);
        return startm(pp, true, false);
    }
    lock(&s.lock);
    if s.gcwaiting.load(SeqCst) {
        (*pp).status.store(Pgcstop, SeqCst);
        (*pp).gc_stop_time = nanotime();
        stopped_one();
        return unlock(&s.lock);
    }
    if take_safe_point(pp) {
        safe_point_reached(pp);
    }
    if !s.runq.empty() {
        unlock(&s.lock);
        return startm(pp, false, false);
    }
    // If this is the last running P and nobody is polling the network, another M must do it.
    if s.npidle.load(SeqCst) == gomaxprocs() - 1 && s.lastpoll.load(SeqCst) != 0 {
        unlock(&s.lock);
        return startm(pp, false, false);
    }
    let when = wake_time(pp);
    pidleput(pp, 0);
    unlock(&s.lock);
    if when != 0 {
        wake_net_poller(when);
    }
}

/// Tries to add one more P to run goroutines.
unsafe fn wakep() {
    let s = sched();
    if s.nmspinning.load(SeqCst) != 0 || s.nmspinning.compare_exchange(0, 1, SeqCst, SeqCst).is_err() {
        return;
    }
    let mp = getm();
    (*mp).locks += 1;
    lock(&s.lock);
    let pp = pidleget_spinning(0).0;
    if pp.is_null() {
        s.nmspinning.fetch_sub(1, SeqCst);
        unlock(&s.lock);
        return releasem(mp);
    }
    unlock(&s.lock);
    startm(pp, true, false);
    releasem(mp);
}

/// Stops the current M, which is locked to a goroutine, until that is runnable. On g0.
unsafe fn stoplockedm() {
    let mp = getm();
    if (*mp).lockedg.is_null() || (*(*mp).lockedg).lockedm != mp {
        throw("stoplockedm: inconsistent locking");
    }
    if !(*mp).p.is_null() {
        handoffp(releasep());
    }
    incidlelocked(1);
    m_park();
    if readgstatus((*mp).lockedg) & !Gscan != Grunnable {
        dumpgstatus((*mp).lockedg);
        throw("stoplockedm: not runnable");
    }
    acquirep((*mp).nextp);
    (*mp).nextp = null_mut();
}
/// Has the M that `gp` is locked to run it, with the processor of the current one. On g0.
unsafe fn startlockedm(gp: *mut G) {
    let mp = (*gp).lockedm;
    if mp == getm() || !(*mp).nextp.is_null() {
        throw("startlockedm: locked to me or m has p");
    }
    incidlelocked(-1);
    (*mp).nextp = releasep();
    notewakeup(&(*mp).park);
    stopm();
}

/// A processor has stopped for `stop_the_world_with_sema`. `sched.lock` is held.
unsafe fn stopped_one() {
    sched().stopwait -= 1;
    if sched().stopwait == 0 {
        notewakeup(&sched().stopnote);
    }
}
/// Stops the current M until the world is started. On g0.
unsafe fn gcstopm() {
    let mp = getm();
    if (*mp).spinning {
        (*mp).spinning = false;
        sched().nmspinning.fetch_sub(1, SeqCst);
    }
    let pp = releasep();
    lock(&sched().lock);
    (*pp).status.store(Pgcstop, SeqCst);
    (*pp).gc_stop_time = nanotime();
    stopped_one();
    unlock(&sched().lock);
    stopm();
}

// ---- stopping the world

/// Value of `stopwait` if the program is ending.
const FREEZE: i32 = 0x7fffffff;
static FREEZING: AtomicBool = AtomicBool::new(false);

/// Like `stop_the_world_with_sema`, but tries only for some time, and never ends. For a fatal panic.
pub unsafe fn freezetheworld() {
    FREEZING.store(true, SeqCst);
    for _ in 0..5 {
        sched().stopwait = FREEZE;
        sched().gcwaiting.store(true, SeqCst);
        if !preemptall() {
            break;
        }
        rt_usleep(1000);
    }
    rt_usleep(1000);
    preemptall();
    rt_usleep(1000);
}

/// When the world began to stop and had stopped, and the processor time lost in between: the last fields
/// of type worldStop.
#[repr(C)]
pub struct StopTimes {
    start: i64,
    finish: i64,
    cpu: i64,
}
/// On g0, with the semaphore worldsema held by the goroutine that called systemstack, whose status
/// is Gwaiting, so that others can scan its stack. Afterwards no goroutine runs Go code but that one,
/// and all of them have saved where they are: in `sched`, or in `syscallsp` if that is not 0.
#[no_mangle]
pub unsafe extern "C" fn rt_stop_the_world_with_sema(times: *mut StopTimes) {
    let (mp, s) = (getm(), sched());
    if (*mp).locks > 0 {
        throw("stopTheWorld: holding locks");
    }
    lock(&s.lock);
    let start = nanotime();
    s.stopwait = gomaxprocs();
    s.gcwaiting.store(true, SeqCst);
    preemptall();
    (*(*mp).p).status.store(Pgcstop, SeqCst);
    (*(*mp).p).gc_stop_time = start;
    s.stopwait -= 1;
    for pp in active_ps() {
        if let Some(t) = SyscallingThread::block(pp) {
            t.release_p(Pgcstop);
            (*pp).gc_stop_time = nanotime();
            s.stopwait -= 1;
            t.resume();
        }
    }
    let now = nanotime();
    loop {
        let pp = pidleget(now).0;
        if pp.is_null() {
            break;
        }
        (*pp).status.store(Pgcstop, SeqCst);
        (*pp).gc_stop_time = nanotime();
        s.stopwait -= 1;
    }
    let wait = s.stopwait > 0;
    unlock(&s.lock);
    if wait {
        while !notetsleep(&s.stopnote, 100_000) {
            preemptall();
        }
        noteclear(&s.stopnote);
    }
    let finish = nanotime();
    if FREEZING.load(SeqCst) {
        // Some other goroutine is ending the program.
        loop {
            libc::pause();
        }
    }
    if s.stopwait != 0 || active_ps().any(|pp| status(pp) != Pgcstop) {
        throw("stopTheWorld: not stopped");
    }
    let mut cpu = 0;
    for pp in active_ps() {
        if (*pp).gc_stop_time == 0 {
            throw("stopTheWorld: broken CPU time accounting");
        }
        cpu += finish - std::mem::take(&mut (*pp).gc_stop_time);
    }
    *times = StopTimes { start, finish, cpu };
}
/// On g0. Returns `now`, or the time if that is 0.
#[no_mangle]
pub unsafe extern "C" fn rt_start_the_world_with_sema(now: i64) -> i64 {
    let (mp, s) = (getm(), sched());
    (*mp).locks += 1;
    if netpoll::inited() {
        let (mut list, delta) = netpoll(0);
        injectglist(&mut list);
        netpoll::adjust_waiters(delta);
    }
    lock(&s.lock);
    let procs = if NEWPROCS != 0 { std::mem::replace(&mut *addr_of_mut!(NEWPROCS), 0) } else { gomaxprocs() };
    let mut p1 = procresize(procs);
    s.gcwaiting.store(false, SeqCst);
    wake_sysmon();
    unlock(&s.lock);
    while !p1.is_null() {
        let pp = p1;
        p1 = (*pp).link;
        let mp = (*pp).m;
        if mp.is_null() {
            newm(None, pp, -1);
        } else {
            (*pp).m = null_mut();
            (*mp).nextp = pp;
            notewakeup(&(*mp).park);
        }
    }
    // Capture start-the-world time before doing clean-up tasks.
    let now = if now == 0 { nanotime() } else { now };
    // With excessive work in the local or global queues, another M is needed.
    wakep();
    releasem(mp);
    now
}

// ---- safe points

/// Calls the func value `f` for every P when that reaches a safe point. On g0, the user goroutine
/// being in the status Gwaiting. Oracle: forEachPInternal.
#[no_mangle]
pub unsafe extern "C" fn rt_for_each_p(f: *const Code) {
    let (mp, s) = (getm(), sched());
    (*mp).locks += 1;
    let me = (*mp).p;
    lock(&s.lock);
    if s.safe_point_wait != 0 {
        throw("forEachP: sched.safePointWait != 0");
    }
    s.safe_point_wait = gomaxprocs() - 1;
    s.safe_point_fn = f;
    // Ask all Ps to run the safe point function.
    active_ps().filter(|pp| *pp != me).for_each(|pp| (*pp).run_safe_point_fn.store(1, SeqCst));
    preemptall();
    // Any P entering Pidle or a system call from now on will observe run_safe_point_fn == 1 and will
    // call the function when changing its status. Run it for all idle Ps, which stay so, as we hold
    // sched.lock.
    let mut pp = s.pidle.load(Relaxed);
    while !pp.is_null() {
        if take_safe_point(pp) {
            rt_call2(f, pp.cast(), null_mut());
            s.safe_point_wait -= 1;
        }
        pp = (*pp).link;
    }
    let wait = s.safe_point_wait > 0;
    unlock(&s.lock);
    rt_call2(f, me.cast(), null_mut());
    // Force Ps currently in a system call into Pidle and hand them off to induce safe point function
    // execution.
    for pp in active_ps() {
        if (*pp).run_safe_point_fn.load(SeqCst) != 1 {
            continue;
        }
        if let Some(t) = SyscallingThread::block(pp) {
            t.release_p(Pidle);
            t.resume();
            handoffp(pp);
        }
    }
    if wait {
        // Wait for 100us, then try to re-preempt in case of any races.
        while !notetsleep(&s.safe_point_note, 100_000) {
            preemptall();
        }
        noteclear(&s.safe_point_note);
    }
    if s.safe_point_wait != 0 {
        throw("forEachP: not done");
    }
    if active_ps().any(|pp| (*pp).run_safe_point_fn.load(SeqCst) != 0) {
        throw("forEachP: P did not run fn");
    }
    lock(&s.lock);
    s.safe_point_fn = null();
    unlock(&s.lock);
    releasem(mp);
}
unsafe fn take_safe_point(pp: *mut P) -> bool {
    (*pp).run_safe_point_fn.load(SeqCst) != 0 && (*pp).run_safe_point_fn.compare_exchange(1, 0, SeqCst, SeqCst).is_ok()
}
/// `sched.lock` is held.
unsafe fn safe_point_reached(pp: *mut P) {
    let s = sched();
    rt_call2(s.safe_point_fn, pp.cast(), null_mut());
    s.safe_point_wait -= 1;
    if s.safe_point_wait == 0 {
        notewakeup(&s.safe_point_note);
    }
}
/// Runs the safe point function, if any, for the current P. Must be checked on any transition into
/// Pidle or a system call, on g0. Oracle: runSafePointFn.
unsafe fn run_safe_point_fn() {
    let pp = (*getm()).p;
    // Resolve the race between forEachP running the safe-point function on this P's behalf and this P
    // running the safe-point function directly.
    if !take_safe_point(pp) {
        return;
    }
    let s = sched();
    rt_call2(s.safe_point_fn, pp.cast(), null_mut());
    lock(&s.lock);
    s.safe_point_wait -= 1;
    if s.safe_point_wait == 0 {
        notewakeup(&s.safe_point_note);
    }
    unlock(&s.lock);
}

/// `sched.lock` is held.
unsafe fn wake_sysmon() {
    if sched().sysmonwait.load(SeqCst) {
        sched().sysmonwait.store(false, SeqCst);
        notewakeup(&sched().sysmonnote);
    }
}

unsafe fn preemptall() -> bool {
    let mut any = false;
    for pp in active_ps() {
        any |= status(pp) == Prunning && preemptone(pp);
    }
    any
}
unsafe fn preemptone(pp: *mut P) -> bool {
    let mp = (*pp).m;
    if mp.is_null() || mp == getm() {
        return false;
    }
    let gp = (*mp).curg;
    if gp.is_null() || gp == (*mp).g0 || readgstatus(gp) & !Gscan == Gsyscall {
        return false;
    }
    stack::request_remote(mp, gp);
    true
}
#[no_mangle]
pub unsafe extern "C" fn rt_preemptone(pp: *mut P) -> bool {
    preemptone(pp)
}
/// For suspendG, which has set the bit Gscan, so that `gp` runs on this M.
#[no_mangle]
pub unsafe extern "C" fn rt_preemptg(gp: *mut G) {
    let mp = std::ptr::read_volatile(&(*gp).m);
    if !mp.is_null() {
        stack::request_remote(mp, gp);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_reset_guard(gp: *mut G) {
    (*gp).stackguard0 = stack::guard(gp);
}
/// Oracle: canPreemptM.
pub unsafe fn can_preempt(mp: *const M) -> bool {
    let (pp, gp) = ((*mp).p, (*mp).curg);
    (*mp).locks == 0 && (*mp).mallocing == 0 && (*mp).preemptoff.len == 0 && !pp.is_null() && status(pp) == Prunning
        && !gp.is_null() && readgstatus(gp) & !Gscan != Gsyscall
}

// ---- finding work

/// On g0.
unsafe fn execute(gp: *mut G, inherit_time: bool) -> ! {
    let mp = getm();
    (*mp).curg = gp;
    (*gp).m = mp;
    casgstatus(gp, Grunnable, Grunning);
    (*gp).waitsince = 0;
    (*gp).preempt = false;
    (*gp).runs = (*gp).runs.wrapping_add(1);
    crate::cpuprof::sync_thread(mp);
    (*gp).stackguard0 = stack::guard(gp);
    if !inherit_time {
        (*(*mp).p).schedtick = (*(*mp).p).schedtick.wrapping_add(1);
    }
    rt_gogo(gp)
}

/// When the next timer of `pp` expires, or 0. Oracle: (*timers).wakeTime.
unsafe fn wake_time(pp: *const P) -> i64 {
    let t = &(*pp).timers;
    let next = t.min_when_modified.load(SeqCst);
    let when = t.min_when_heap.load(SeqCst);
    if when == 0 || next != 0 && next < when { next } else { when }
}
/// Runs expired timers of `pp`. Returns the current time, if known, when the next one expires, or 0,
/// and whether any ran. Oracle: (*timers).check, whose first half this is.
unsafe fn check_timers(pp: *mut P, mut now: i64) -> (i64, i64, bool) {
    let next = wake_time(pp);
    if next == 0 {
        return (now, 0, false);
    }
    if now == 0 {
        now = nanotime();
    }
    let t = &(*pp).timers;
    let force = pp == (*getm()).p && t.zombies.load(SeqCst) > t.len.load(SeqCst) as i32 / 4;
    if now < next && !force {
        return (now, next, false);
    }
    let (mut until, mut ran) = (0, 0);
    now = (program().hooks.check_timers)(addr_of_mut!((*pp).timers).cast(), now, &mut until, &mut ran);
    (now, until, ran != 0)
}
/// Oracle: timeSleepUntil.
unsafe fn time_sleep_until() -> i64 {
    lock(&ALLPLOCK);
    let next = active_ps().map(|pp| wake_time(pp)).filter(|w| *w != 0).min().unwrap_or(i64::MAX);
    unlock(&ALLPLOCK);
    next
}
#[no_mangle]
pub unsafe extern "C" fn rt_time_sleep_until() -> i64 {
    time_sleep_until()
}

unsafe fn become_spinning(mp: *mut M) {
    (*mp).spinning = true;
    sched().nmspinning.fetch_add(1, SeqCst);
    sched().needspinning.store(0, SeqCst);
}
/// Takes a batch from the global queue. `sched.lock` is held.
unsafe fn globrunq_to(pp: *mut P) -> *mut G {
    let mut q = GQueue::new();
    let gp = globrunqgetbatch(RUNQ as i32 / 2, &mut q);
    unlock(&sched().lock);
    if !gp.is_null() {
        runqputbatch(pp, &mut q);
        if !q.empty() {
            throw("Couldn't put Gs into empty local runq");
        }
    }
    gp
}

/// Finds a runnable goroutine to execute, and blocks until there is one. Returns also whether it
/// inherits the time slice. On g0.
unsafe fn find_runnable() -> (*mut G, bool) {
    let (mp, s) = (getm(), sched());
    'top: loop {
        let pp = (*mp).p;
        if s.gcwaiting.load(SeqCst) {
            gcstopm();
            continue;
        }
        if (*pp).run_safe_point_fn.load(SeqCst) != 0 {
            run_safe_point_fn();
        }
        // `now` and `poll_until` are used later, see below.
        let (mut now, mut poll_until, _) = check_timers(pp, 0);

        // Try to schedule a GC worker.
        if gc::blacken_enabled() {
            let gp = (hooks().find_gc_worker)(pp, now);
            if !gp.is_null() {
                // If about to schedule a not-normal goroutine, wake a P if there is one (tryWakeP).
                wakep();
                return (gp, false);
            }
        }

        // Look at the global queue once in a while for fairness. Otherwise two goroutines that
        // constantly respawn each other can occupy the local queue.
        if (*pp).schedtick % 61 == 0 && s.runq.size != 0 {
            lock(&s.lock);
            let gp = s.runq.pop();
            unlock(&s.lock);
            if !gp.is_null() {
                return (gp, false);
            }
        }
        (hooks().wake_finalizers)();
        let (gp, inherit) = runqget(pp);
        if !gp.is_null() {
            return (gp, inherit);
        }
        if s.runq.size != 0 {
            lock(&s.lock);
            let gp = globrunq_to(pp);
            if !gp.is_null() {
                return (gp, false);
            }
        }
        // Poll the network before stealing. Only one M does it, or many of them contend in the kernel.
        if netpoll::inited() && netpoll::any_waiters() && s.lastpoll.load(SeqCst) != 0 && s.polling_net.swap(1, SeqCst) == 0 {
            let (mut list, delta) = netpoll(0);
            s.polling_net.store(0, SeqCst);
            if !list.head.is_null() {
                let gp = list.pop();
                injectglist(&mut list);
                netpoll::adjust_waiters(delta);
                casgstatus(gp, Gwaiting, Grunnable);
                return (gp, false);
            }
        }
        // Spinning Ms: steal work from other Ps. At most half as many as there are busy Ps.
        if (*mp).spinning || 2 * s.nmspinning.load(SeqCst) < gomaxprocs() - s.npidle.load(SeqCst) {
            if !(*mp).spinning {
                become_spinning(mp);
            }
            let w = steal_work(now);
            if !w.gp.is_null() {
                return (w.gp, w.inherit_time);
            }
            if w.new_work {
                continue;
            }
            now = w.now;
            if w.poll_until != 0 && (poll_until == 0 || w.poll_until < poll_until) {
                poll_until = w.poll_until;
            }
        }

        // If we're in the GC mark phase, can safely scan and blacken objects, and have work to do, run
        // idle-time marking rather than give up the P.
        if gc::blacken_enabled() && (hooks().should_schedule_worker)(pp) {
            let gp = (hooks().idle_worker)(pp);
            if !gp.is_null() {
                casgstatus(gp, Gwaiting, Grunnable);
                return (gp, false);
            }
        }

        // There is nothing to do. Return the P, and then look again at everything.
        let n = gomaxprocs() as usize;
        lock(&s.lock);
        if s.gcwaiting.load(SeqCst) || (*pp).run_safe_point_fn.load(SeqCst) != 0 {
            unlock(&s.lock);
            continue;
        }
        if !s.runq.empty() {
            return (globrunq_to(pp), false);
        }
        if !(*mp).spinning && s.needspinning.load(SeqCst) == 1 {
            // See "Delicate dance" below.
            become_spinning(mp);
            unlock(&s.lock);
            continue;
        }
        releasep();
        now = pidleput(pp, now);
        unlock(&s.lock);

        // Delicate dance: thread transitions from spinning to non-spinning state, potentially
        // concurrently with submission of new work. We must drop nmspinning first and then check all
        // sources again (with #StoreLoad memory barrier in between).
        let was_spinning = (*mp).spinning;
        if was_spinning {
            (*mp).spinning = false;
            if s.nmspinning.fetch_sub(1, SeqCst) <= 0 {
                throw("findRunnable: negative nmspinning");
            }
            lock(&s.lock);
            if !s.runq.empty() {
                let pp = pidleget_spinning(0).0;
                if !pp.is_null() {
                    let gp = globrunq_to(pp);
                    acquirep(pp);
                    become_spinning(mp);
                    return (gp, false);
                }
            }
            unlock(&s.lock);
            // The Ps may have been replaced meanwhile, but their structures remain.
            for id in 0..n {
                if !IDLEP_MASK.read(id) && !runqempty(allp(id)) {
                    lock(&s.lock);
                    let pp = pidleget_spinning(0).0;
                    unlock(&s.lock);
                    if pp.is_null() {
                        break;
                    }
                    acquirep(pp);
                    become_spinning(mp);
                    continue 'top;
                }
            }
            // Check again for idle-priority GC work. Oracle: checkIdleGCNoP.
            if gc::blacken_enabled() && (hooks().need_idle_worker)() {
                lock(&s.lock);
                let (pp, now) = pidleget_spinning(0);
                if !pp.is_null() {
                    let gp = if gc::blacken_enabled() { (hooks().idle_worker)(pp) } else { null_mut() };
                    if gp.is_null() {
                        pidleput(pp, now);
                    } else {
                        unlock(&s.lock);
                        acquirep(pp);
                        become_spinning(mp);
                        casgstatus(gp, Gwaiting, Grunnable);
                        return (gp, false);
                    }
                }
                unlock(&s.lock);
            }
            for id in (0..n).filter(|id| TIMERP_MASK.read(*id)) {
                let w = wake_time(allp(id));
                if w != 0 && (poll_until == 0 || w < poll_until) {
                    poll_until = w;
                }
            }
        }

        // Poll the network until the next timer.
        if netpoll::inited() && (netpoll::any_waiters() || poll_until != 0) && s.lastpoll.swap(0, SeqCst) != 0 {
            s.poll_until.store(poll_until, SeqCst);
            let mut delay = -1;
            if poll_until != 0 {
                if now == 0 {
                    now = nanotime();
                }
                delay = (poll_until - now).max(0);
            }
            let (mut list, delta) = netpoll(delay);
            now = nanotime();
            s.poll_until.store(0, SeqCst);
            s.lastpoll.store(now, SeqCst);
            lock(&s.lock);
            let pp = pidleget(now).0;
            unlock(&s.lock);
            if pp.is_null() {
                injectglist(&mut list);
                netpoll::adjust_waiters(delta);
            } else {
                acquirep(pp);
                if !list.head.is_null() {
                    let gp = list.pop();
                    injectglist(&mut list);
                    netpoll::adjust_waiters(delta);
                    casgstatus(gp, Gwaiting, Grunnable);
                    return (gp, false);
                }
                if was_spinning {
                    become_spinning(mp);
                }
                continue;
            }
        } else if poll_until != 0 && netpoll::inited() {
            let until = s.poll_until.load(SeqCst);
            if until == 0 || until > poll_until {
                netpoll::netpoll_break();
            }
        }
        stopm();
    }
}

struct Stolen {
    gp: *mut G,
    inherit_time: bool,
    now: i64,
    poll_until: i64,
    /// There may be new work to be read.
    new_work: bool,
}
/// Attempts to steal a runnable goroutine or timer from any P.
unsafe fn steal_work(now: i64) -> Stolen {
    let mp = getm();
    let pp = (*mp).p;
    let mut r = Stolen { gp: null_mut(), inherit_time: false, now, poll_until: 0, new_work: false };
    const TRIES: usize = 4;
    for i in 0..TRIES {
        let timers_or_next = i == TRIES - 1;
        let mut order = StealOrder::start(cheaprand(mp));
        while let Some(id) = order.next() {
            if sched().gcwaiting.load(SeqCst) {
                r.new_work = true;
                return r;
            }
            let p2 = allp(id);
            if pp == p2 {
                continue;
            }
            // Timers last, as they may belong to a P that is about to run them itself.
            if timers_or_next && TIMERP_MASK.read(id) {
                let (now, w, ran) = check_timers(p2, r.now);
                r.now = now;
                if w != 0 && (r.poll_until == 0 || w < r.poll_until) {
                    r.poll_until = w;
                }
                if ran {
                    // The timers may have made goroutines ready, in our queue.
                    (r.gp, r.inherit_time) = runqget(pp);
                    if !r.gp.is_null() {
                        return r;
                    }
                    r.new_work = true;
                }
            }
            if !IDLEP_MASK.read(id) {
                r.gp = runqsteal(pp, p2, timers_or_next);
                if !r.gp.is_null() {
                    return r;
                }
            }
        }
    }
    r
}

/// Wakes the thread in netpoll if it would sleep too long, or another one.
#[no_mangle]
pub unsafe extern "C" fn rt_wake_net_poller(when: i64) {
    wake_net_poller(when)
}
unsafe fn wake_net_poller(when: i64) {
    if sched().lastpoll.load(SeqCst) == 0 {
        // Somebody is polling. A race is harmless: he looks at the timers before he blocks.
        let until = sched().poll_until.load(SeqCst);
        if until == 0 || until > when {
            netpoll::netpoll_break();
        }
    } else {
        wakep();
    }
}

/// Makes goroutines runnable, with or without a P. Empties the list.
unsafe fn injectglist(list: &mut GList) {
    if list.head.is_null() {
        return;
    }
    let mut q = GQueue::new();
    loop {
        let gp = list.pop();
        if gp.is_null() {
            break;
        }
        casgstatus(gp, Gwaiting, Grunnable);
        q.push_back(gp);
    }
    let start_idle = |n: i32| {
        for _ in 0..n {
            lock(&sched().lock);
            let pp = pidleget_spinning(0).0;
            if pp.is_null() {
                return unlock(&sched().lock);
            }
            startm(pp, false, true);
            unlock(&sched().lock);
        }
    };
    let inject = |q: &mut GQueue| {
        let n = q.size;
        lock(&sched().lock);
        sched().runq.push_back_all(std::mem::replace(q, GQueue::new()));
        unlock(&sched().lock);
        n
    };
    let pp = (*getm()).p;
    if pp.is_null() {
        let n = inject(&mut q);
        return start_idle(n);
    }
    let mut globq = GQueue::new();
    for _ in 0..sched().npidle.load(SeqCst) {
        if q.empty() {
            break;
        }
        globq.push_back(q.pop());
    }
    if !globq.empty() {
        let n = inject(&mut globq);
        start_idle(n);
    }
    runqputbatch(pp, &mut q);
    if !q.empty() {
        inject(&mut q);
    }
    // Some P may have become idle after we looked.
    wakep();
}

/// One round of the scheduler: finds a goroutine and runs it. On g0.
unsafe fn schedule() -> ! {
    let mp = getm();
    if (*mp).locks != 0 || (*mp).incgo {
        throw("schedule: holding locks or in cgo");
    }
    if !(*mp).lockedg.is_null() {
        stoplockedm();
        execute((*mp).lockedg, false);
    }
    init_random(mp);
    loop {
        let (gp, inherit_time) = find_runnable();
        // Some other goroutine runs in place of the mark worker that procresize has assigned.
        release_next_worker((*mp).p);
        // This thread is going to run a goroutine and is not spinning any more, so if there is
        // work, somebody else must look for it.
        if (*mp).spinning {
            (*mp).spinning = false;
            if sched().nmspinning.fetch_sub(1, SeqCst) <= 0 {
                throw("resetspinning: negative nmspinning");
            }
            wakep();
        }
        if sched().disable_user && !(*gp).system {
            // Scheduling of this goroutine is disabled. Put it on the list of pending runnable goroutines
            // for when we re-enable user scheduling and look again.
            lock(&sched().lock);
            if sched().disable_user {
                sched().disabled.push_back(gp);
                unlock(&sched().lock);
                continue;
            }
            unlock(&sched().lock);
        }
        if !(*gp).lockedm.is_null() {
            // Hands off its own P to the locked M, then blocks waiting for a new P.
            startlockedm(gp);
            continue;
        }
        execute(gp, inherit_time);
    }
}

static RAND_READY: AtomicBool = AtomicBool::new(false);
/// randinit has been called.
#[no_mangle]
pub unsafe extern "C" fn rt_rand_ready() {
    RAND_READY.store(true, Release);
    init_random(getm());
}
/// Of the Go part of the M. Not when it is created, as that can happen without a P.
pub unsafe fn init_random(mp: *mut M) {
    if !(*mp).rand_init && RAND_READY.load(Acquire) {
        (*mp).rand_init = true;
        (hooks().minit)(mp);
    }
}

unsafe fn dropg() {
    let mp = getm();
    (*(*mp).curg).m = null_mut();
    (*mp).curg = null_mut();
}

// ---- blocking and waking goroutines

/// Puts the current goroutine into a waiting state and calls unlockf(gp, lock) on g0. If that returns
/// false, the goroutine is resumed. `unlockf` may be null.
#[no_mangle]
pub unsafe extern "C" fn rt_gopark(unlockf: *const Code, lock: *mut u8, reason: u8) {
    let mp = getm();
    let gp = (*mp).curg;
    if gp != getg() || readgstatus(gp) & !Gscan != Grunning {
        throw("gopark: bad g status");
    }
    (*mp).waitlock = lock;
    (*mp).waitunlockf = unlockf;
    (*gp).waitreason = reason;
    rt_mcall_fn(park_m);
}
/// Parks the current goroutine after `lock` has been released. For this library.
pub unsafe fn goparkunlock(lock: *const Mutex, reason: u8) {
    unsafe extern "C" fn commit(_: *mut G, lock: *const Mutex) -> usize {
        unlock(lock);
        1
    }
    static COMMIT: unsafe extern "C" fn(*mut G, *const Mutex) -> usize = commit;
    rt_gopark(addr_of!(COMMIT).cast(), lock as *mut u8, reason);
}
unsafe extern "C" fn park_m(gp: *mut G) -> ! {
    let mp = getm();
    let bubble = (*gp).bubble;
    let active = |n| {
        if !bubble.is_null() {
            (program().hooks.bubble_active)(bubble, n);
        }
    };
    // If gp is in a bubble, the bubble must not become idle until unlockf has returned.
    active(1);
    casgstatus(gp, Grunning, Gwaiting);
    dropg();
    let f = std::mem::replace(&mut (*mp).waitunlockf, null());
    if !f.is_null() {
        let lock = std::mem::replace(&mut (*mp).waitlock, null_mut());
        if rt_call2(f, gp.cast(), lock).0 as u8 == 0 {
            casgstatus(gp, Gwaiting, Grunnable);
            active(-1);
            execute(gp, true);
        }
    }
    active(-1);
    schedule()
}

/// Marks a waiting goroutine as runnable.
pub unsafe fn ready(gp: *mut G, next: bool) {
    let mp = getm();
    (*mp).locks += 1;
    if readgstatus(gp) & !Gscan != Gwaiting {
        dumpgstatus(gp);
        throw("bad g->status in ready");
    }
    casgstatus(gp, Gwaiting, Grunnable);
    runqput((*mp).p, gp, next);
    wakep();
    releasem(mp);
}
#[no_mangle]
pub unsafe extern "C" fn rt_goready(gp: *mut G) {
    ready(gp, true)
}
#[no_mangle]
pub unsafe extern "C" fn rt_ready(gp: *mut G, next: bool) {
    ready(gp, next)
}
#[no_mangle]
pub unsafe extern "C" fn rt_injectglist(list: *mut GList) {
    injectglist(&mut *list)
}
/// `sched.lock` is held. Empties the queue.
#[no_mangle]
pub unsafe extern "C" fn rt_globrunqputbatch(q: *mut GQueue) {
    sched().runq.push_back_all(std::mem::replace(&mut *q, GQueue::new()));
}
/// Takes all goroutines from the queue of the current P.
#[no_mangle]
pub unsafe extern "C" fn rt_runqdrain(pp: *mut P, q: *mut GQueue) {
    *q = GQueue::new();
    loop {
        let gp = runqget(pp).0;
        if gp.is_null() {
            return;
        }
        (*q).push_back(gp);
    }
}
/// Enables or disables the scheduling of user goroutines. Does not stop those that are running.
#[no_mangle]
pub unsafe extern "C" fn rt_sched_enable_user(enable: bool) {
    let s = sched();
    lock(&s.lock);
    if s.disable_user != enable {
        return unlock(&s.lock);
    }
    s.disable_user = !enable;
    if !enable {
        return unlock(&s.lock);
    }
    let q = std::mem::replace(&mut s.disabled, GQueue::new());
    let n = q.size;
    s.runq.push_back_all(q);
    unlock(&s.lock);
    for _ in 0..n {
        if s.npidle.load(SeqCst) == 0 {
            break;
        }
        startm(null_mut(), false, false);
    }
}
/// Is there work for the current P other than marking? Oracle: pollWork.
#[no_mangle]
pub unsafe extern "C" fn rt_pollwork() -> bool {
    let s = sched();
    if s.runq.size != 0 || !runqempty((*getm()).p) {
        return true;
    }
    if netpoll::inited() && netpoll::any_waiters() && s.lastpoll.load(SeqCst) != 0 {
        let (mut list, delta) = netpoll(0);
        if !list.head.is_null() {
            injectglist(&mut list);
            netpoll::adjust_waiters(delta);
            return true;
        }
    }
    false
}

unsafe fn gosched_impl(gp: *mut G, preempted: bool) -> ! {
    let pp = (*(*gp).m).p;
    casgstatus(gp, Grunning, Grunnable);
    dropg();
    if preempted && sched().gcwaiting.load(SeqCst) {
        // Preempted for STW: keep it on the same P, where its caches are.
        runqput(pp, gp, true);
    } else {
        lock(&sched().lock);
        sched().runq.push_back(gp);
        unlock(&sched().lock);
    }
    if MAINSTARTED.load(Relaxed) {
        wakep();
    }
    schedule()
}
unsafe extern "C" fn gosched_m(gp: *mut G) -> ! {
    gosched_impl(gp, false)
}
pub unsafe extern "C" fn gopreempt_m(gp: *mut G) -> ! {
    gosched_impl(gp, true)
}
/// The goroutine stops for `suspendG`, whose caller makes it ready again.
pub unsafe extern "C" fn preempt_park(gp: *mut G) -> ! {
    // Transition from Grunning to Gscan|Gpreempted. We can't be in Grunning when we dropg, because then
    // we'd be running without an M, but the moment we're in Gpreempted, something could claim this
    // goroutine before we've fully cleaned it up.
    while (*gp).atomicstatus.compare_exchange(Grunning, Gscan | Gpreempted, SeqCst, SeqCst).is_err() {
        std::hint::spin_loop();
    }
    if !(*gp).bubble.is_null() {
        (hooks().bubble_status)((*gp).bubble, gp, Grunning, Gpreempted);
    }
    dropg();
    (*gp).atomicstatus.store(Gpreempted, SeqCst);
    schedule()
}
unsafe extern "C" fn goyield_m(gp: *mut G) -> ! {
    let pp = (*(*gp).m).p;
    casgstatus(gp, Grunning, Grunnable);
    dropg();
    runqput(pp, gp, false);
    schedule()
}
#[no_mangle]
pub unsafe extern "C" fn rt_gosched() {
    rt_mcall_fn(gosched_m);
}
#[no_mangle]
pub unsafe extern "C" fn rt_is_system(gp: *const G) -> bool {
    (*gp).system
}
#[no_mangle]
pub unsafe extern "C" fn rt_procid(mp: *const M) -> u64 {
    (*mp).procid as u64
}
/// Does the current goroutine, which belongs to the runtime, run a function of the program?
#[no_mangle]
pub unsafe extern "C" fn rt_run_user(on: bool) {
    let gp = getg();
    (*gp).system = !on;
    sched().ngsys.fetch_add(if on { -1 } else { 1 }, SeqCst);
}
/// Like `rt_gosched`, but puts the goroutine on the queue of the current P.
#[no_mangle]
pub unsafe extern "C" fn rt_goyield() {
    rt_mcall_fn(goyield_m);
}

/// The current goroutine has ended.
pub unsafe extern "C" fn goexit1() {
    rt_mcall_fn(goexit0);
}
unsafe extern "C" fn goexit0(gp: *mut G) -> ! {
    rt_gdestroy(gp);
    schedule()
}
#[no_mangle]
pub unsafe extern "C" fn rt_gdestroy(gp: *mut G) {
    let mp = getm();
    casgstatus(gp, Grunning, Gdead);
    add_scannable((*mp).p, gp, 0);
    if gc::blacken_enabled() && (*gp).gc_assist_bytes > 0 {
        (hooks().goroutine_ends)(gp);
    }
    if (*gp).system {
        sched().ngsys.fetch_sub(1, SeqCst);
    }
    let locked = !(*gp).lockedm.is_null();
    if locked && (*mp).locked_int != 0 {
        if (*mp).isextra {
            throw("runtime.Goexit called in a thread that was not created by the Go runtime");
        }
        throw("exited a goroutine internally locked to the OS thread");
    }
    (*mp).lockedg = null_mut();
    dropg();
    stack::release(gp);
    reset(gp);
    gfput((*mp).p, gp);
    if locked {
        // The goroutine may have locked this thread because it put it in an unusual state.
        rt_mexit((*mp).base);
    }
}
/// Tells the pacer how much stack it has to expect of `gp`. The oracle counts the size of the stack, which is
/// at least twice of what is in use. Here that is not known until the stack grows beyond
/// `stack::INITIAL`, so until then it counts as `bytes`.
pub unsafe fn add_scannable(pp: *mut P, gp: *mut G, bytes: usize) {
    let old = std::mem::replace(&mut (*gp).scannable, bytes);
    if old != bytes {
        (hooks().add_scannable)(pp, bytes as i64 - old as i64);
    }
}
/// The smallest stack of the oracle.
const MIN_STACK: usize = 2048;
/// Clears everything but what belongs to the structure for ever, and what others look at meanwhile: the
/// status and `gcscandone`.
unsafe fn reset(gp: *mut G) {
    use std::mem::offset_of;
    let stack_size = (*gp).stack_size;
    let status = offset_of!(G, atomicstatus);
    let scanned = offset_of!(G, gcscandone);
    for (from, to) in [(offset_of!(G, stackguard0), status), (status + 4, scanned), (scanned + 1, size_of::<G>())] {
        std::ptr::write_bytes(gp.cast::<u8>().add(from), 0, to - from);
    }
    (*gp).stack_size = stack_size;
}

/// Makes a system call on every thread. The world is stopped. `a` is the number, six arguments
/// and the result. Returns the errno of the first call, after which no other thread makes it.
/// Port of syscall_runtime_doAllThreadsSyscall (os_linux.go).
#[no_mangle]
pub unsafe extern "C" fn rt_all_threads_syscall(a: *mut [usize; 8]) -> usize {
    // No thread is being created while this is held, and those that exist get ready soon.
    rt_before_exec();
    lock(&sched().lock);
    let others = || {
        let mut mp = rt_allm;
        std::iter::from_fn(move || {
            let r = mp;
            if !r.is_null() {
                mp = (*r).alllink;
            }
            (!r.is_null()).then_some(r)
        })
        .filter(|mp| *mp != getm())
    };
    // Those that wait for the template thread do not exist yet.
    let waiting = |mp: &*mut M| (*(*mp)).nextp.is_null() || !(**mp).guard.is_null();
    while others().filter(waiting).any(|mp| std::ptr::read_volatile(&(*mp).guard).is_null() && !(*mp).isextra) {
        rt_usleep(10);
    }
    let errno = crate::signal::all_threads_syscall(a, others().filter(|mp| !(**mp).guard.is_null()));
    unlock(&sched().lock);
    rt_after_exec();
    errno
}

/// Waits until each of the goroutines that are running or ready to run has blocked, ended or
/// computed for a while since the call.
///
/// Programs expect runtime.GC to find what goroutines no longer use, even those that have only just
/// been woken or are about to end, since the oracle knows which variables are live. Here stacks are
/// scanned conservatively, and a goroutine that was made ready keeps the frames it blocked in until
/// it runs. On a loaded machine that takes long, so what counts is the processor time of its
/// thread. If there is too much work for that, the limit is the time that passes.
#[no_mangle]
pub unsafe extern "C" fn rt_settle() {
    const ENOUGH: i64 = 100_000;
    const LIMIT: i64 = 50_000_000;
    let used = |tid: i32| {
        // Fails if the thread has ended, whose structure may be in use for another one.
        let mut t: libc::timespec = std::mem::zeroed();
        let clock = (!(tid as libc::clockid_t)) << 3 | 6; // CPUCLOCK_SCHED of a thread
        (libc::clock_gettime(clock, &mut t) == 0).then_some(t.tv_sec * 1_000_000_000 + t.tv_nsec)
    };
    struct Waiting {
        gp: *mut G,
        goid: u64,
        /// The thread it was first seen running on, and the time that had used.
        running: Option<(i32, i64)>,
    }
    let busy = |gp: *mut G| matches!(readgstatus(gp) & !Gscan, Grunnable | Grunning);
    let (start, mut list) = (nanotime(), vec![]);
    for_each_g(|gp| {
        if busy(gp) && !(*gp).system && gp != getg() {
            list.push(Waiting { gp, goid: (*gp).goid, running: None });
        }
    });
    while nanotime() - start < LIMIT {
        list.retain_mut(|w| {
            if !busy(w.gp) || (*w.gp).goid != w.goid {
                return false;
            }
            let mp = std::ptr::read_volatile(&(*w.gp).m);
            if mp.is_null() {
                // Preempted after it had a whole time slice, or waiting for its first.
                return w.running.is_none();
            }
            let tid = (*mp).procid;
            match (w.running, used(tid)) {
                (None, Some(now)) => w.running = Some((tid, now)),
                (Some((t, before)), Some(now)) if t == tid => return now - before < ENOUGH,
                _ => return false,
            }
            true
        });
        if list.is_empty() {
            return;
        }
        // Leaves the processor to the others, which may need this one.
        rt_gosched();
        rt_usleep(10);
    }
}

// ---- system calls

/// The goroutine is about to enter a system call or C. `sp` is the stack pointer of the caller of
/// rt_entersyscall, which has saved the registers. What is above it does not change until
/// exitsyscall, so a collection can look at it any time.
pub unsafe extern "C" fn reentersyscall(pc: usize, sp: usize, bp: usize) {
    let gp = getg();
    let mp = (*gp).m;
    (*mp).locks += 1;
    let pp = (*mp).p;
    (*mp).syscalltick = (*pp).syscalltick;
    if (*pp).run_safe_point_fn.load(SeqCst) != 0 {
        systemstack(|| run_safe_point_fn());
    }
    (*mp).oldp = pp;
    ((*gp).syscallpc, (*gp).syscallbp) = (pc, bp);
    (*gp).syscallsp = sp;
    let s = sched();
    if s.gcwaiting.load(SeqCst) {
        // Optimization: if there's a pending STW, we can give up our P to it.
        lock(&s.lock);
        if s.stopwait > 0 && s.stopwait != FREEZE {
            (*pp).m = null_mut();
            (*mp).p = null_mut();
            (*pp).status.store(Pgcstop, SeqCst);
            s.ngsyscall_no_p.fetch_add(1, SeqCst); // We gave up our P voluntarily.
            (*pp).gc_stop_time = nanotime();
            (*pp).syscalltick = (*pp).syscalltick.wrapping_add(1);
            stopped_one();
        }
        unlock(&s.lock);
    }
    casgstatus(gp, Grunning, Gsyscall);
    if s.sysmonwait.load(SeqCst) {
        lock(&s.lock);
        wake_sysmon();
        unlock(&s.lock);
    }
    (*mp).locks -= 1;
}
/// The same if the call is known to block: hands off the processor at once.
pub unsafe extern "C" fn entersyscallblock(pc: usize, sp: usize, bp: usize) {
    let gp = getg();
    let mp = (*gp).m;
    (*mp).locks += 1;
    (*mp).syscalltick = (*(*mp).p).syscalltick;
    (*(*mp).p).syscalltick = (*(*mp).p).syscalltick.wrapping_add(1);
    (*mp).oldp = null_mut();
    ((*gp).syscallpc, (*gp).syscallbp) = (pc, bp);
    (*gp).syscallsp = sp;
    // In this order: the P of a thread in a system call can be taken away at any time.
    sched().ngsyscall_no_p.fetch_add(1, SeqCst);
    systemstack(|| handoffp(releasep()));
    casgstatus(gp, Grunning, Gsyscall);
    (*mp).locks -= 1;
}

#[no_mangle]
pub unsafe extern "C" fn rt_exitsyscall() {
    let gp = getg();
    let mp = (*gp).m;
    (*mp).locks += 1;
    (*gp).waitsince = 0;
    if sched().stopwait == FREEZE {
        // The program is ending.
        loop {
            libc::pause();
        }
    }
    // Whoever takes the P away sets the bit Gscan, so from here on we have it or not.
    casgstatus(gp, Gsyscall, Grunning);
    let oldp = std::mem::replace(&mut (*mp).oldp, null_mut());
    if (*mp).p.is_null() {
        sched().ngsyscall_no_p.fetch_sub(1, SeqCst);
        systemstack(|| {
            let pp = exitsyscall_try_get_p(oldp);
            if !pp.is_null() {
                acquirep(pp);
            }
        });
    }
    if !(*mp).p.is_null() {
        (*(*mp).p).syscalltick = (*(*mp).p).syscalltick.wrapping_add(1);
        (*gp).syscallsp = 0;
        return releasem(mp);
    }
    (*mp).locks -= 1;
    rt_mcall_fn(exitsyscall_no_p);
    (*gp).syscallsp = 0;
    let pp = (*(*gp).m).p;
    (*pp).syscalltick = (*pp).syscalltick.wrapping_add(1);
}
unsafe fn exitsyscall_try_get_p(oldp: *mut P) -> *mut P {
    // The old one, if it is in another system call.
    if !oldp.is_null() {
        if let Some(t) = SyscallingThread::block(oldp) {
            t.release_p(Pidle);
            t.resume();
            return oldp;
        }
    }
    if sched().pidle.load(SeqCst).is_null() {
        return null_mut();
    }
    lock(&sched().lock);
    let pp = pidleget(0).0;
    if !pp.is_null() {
        wake_sysmon();
    }
    unlock(&sched().lock);
    pp
}
/// There is no P: queues the goroutine as runnable.
unsafe extern "C" fn exitsyscall_no_p(gp: *mut G) -> ! {
    casgstatus(gp, Grunning, Grunnable);
    dropg();
    let s = sched();
    lock(&s.lock);
    let pp = pidleget(0).0;
    let mut locked = false;
    if pp.is_null() {
        // Below, we stoplockedm if gp is locked. globrunqput releases ownership of gp, so we must
        // check if gp is locked prior to committing the release by unlocking sched.lock.
        locked = !(*gp).lockedm.is_null();
        s.runq.push_back(gp);
    } else {
        wake_sysmon();
    }
    unlock(&s.lock);
    if !pp.is_null() {
        acquirep(pp);
        execute(gp, false);
    }
    if locked {
        // Wait until another thread schedules gp and so m again.
        stoplockedm();
        execute(gp, false);
    }
    stopm();
    schedule()
}

/// A thread in a system call that has been kept from leaving it, to take its P.
struct SyscallingThread {
    gp: *mut G,
    mp: *mut M,
    pp: *mut P,
    /// Gsyscall, or Gdeadextra if a thread of C code has ended after a callback.
    status: u32,
}
impl SyscallingThread {
    /// Oracle: setBlockOnExitSyscall.
    unsafe fn block(pp: *mut P) -> Option<SyscallingThread> {
        if status(pp) != Prunning {
            return None;
        }
        let mp = std::ptr::read_volatile(&(*pp).m);
        if mp.is_null() {
            return None;
        }
        let gp = std::ptr::read_volatile(&(*mp).curg);
        if gp.is_null() {
            return None;
        }
        let status = readgstatus(gp);
        if status != Gsyscall && status != Gdeadextra || (*gp).atomicstatus.compare_exchange(status, status | Gscan, SeqCst, SeqCst).is_err() {
            return None;
        }
        let t = SyscallingThread { gp, mp, pp, status };
        if (*gp).m != mp || (*mp).p != pp {
            t.resume();
            return None;
        }
        Some(t)
    }
    unsafe fn release_p(&self, state: u32) {
        (*self.pp).m = null_mut();
        (*self.mp).p = null_mut();
        (*self.pp).status.store(state, SeqCst);
        sched().ngsyscall_no_p.fetch_add(1, SeqCst);
        (*self.pp).syscalltick = (*self.pp).syscalltick.wrapping_add(1);
    }
    unsafe fn resume(&self) {
        (*self.gp).atomicstatus.store(self.status, SeqCst);
    }
}

// ---- creating goroutines

/// The structure and stack of a new goroutine.
unsafe fn malg() -> *mut G {
    lock(&ALLGLOCK);
    let i = allglen();
    if i == stack::max() {
        throw("runtime: too many goroutines");
    }
    let gp = allg(i);
    stack::alloc(gp, i);
    (*gp).atomicstatus.store(Gdead, SeqCst);
    *rt_allgs.ptr.cast::<*mut G>().add(i) = gp;
    (*addr_of!(rt_allgs.len).cast::<AtomicI64>()).store(i as i64 + 1, Release);
    ALLGLEN.store(i + 1, Release);
    unlock(&ALLGLOCK);
    gp
}

/// rt_go, with its return address. May run on g0.
pub unsafe extern "C" fn newproc(f: *const Code, pc: usize) {
    if f.is_null() {
        crate::fatal("go of nil func value");
    }
    let mp = getm();
    (*mp).locks += 1;
    let newg = newproc1(f, getg(), pc, Grunnable, 0, false);
    runqput((*mp).p, newg, true);
    if MAINSTARTED.load(Relaxed) {
        wakep();
    }
    releasem(mp);
}
unsafe fn newproc1(f: *const Code, callergp: *mut G, pc: usize, status: u32, reason: u8, system: bool) -> *mut G {
    let mp = getm();
    (*mp).locks += 1;
    let pp = (*mp).p;
    let mut gp = gfget(pp);
    if gp.is_null() {
        gp = malg();
    } else {
        // Frames have slots that are never set. Old pointers there would keep objects alive.
        std::ptr::write_bytes(((*gp).stack.hi - 4096) as *mut u8, 0, 4096);
    }
    // It begins in rt_gostart. Two more words than needed, for reads slightly beyond the frame.
    let sp = (*gp).stack.hi - 32 - size_of::<Saved>();
    *(sp as *mut Saved) =
        Saved { r15: 0, r14: 0, r13: program().hooks.goexit as *const () as usize, r12: f as usize, rbx: 0, rbp: 0, pc: rt_gostart as *const () as usize + 1 };
    // The stack of a new goroutine is not scanned in a collection that has begun, as all that it has is
    // marked here.
    gc::shade(f.cast());
    (*gp).sched.sp = sp;
    (*gp).parent_goid = (*callergp).goid;
    (*gp).gopc = pc;
    (*gp).startpc = *f as usize;
    (*gp).waitreason = reason;
    if system {
        (*gp).system = true;
        sched().ngsys.fetch_add(1, SeqCst);
    } else {
        (*gp).bubble = (*callergp).bubble;
        gc::shade((*gp).bubble);
        if !(*mp).curg.is_null() {
            (*gp).labels = (*(*mp).curg).labels;
            gc::shade((*gp).labels);
        }
    }
    add_scannable(pp, gp, MIN_STACK);
    (*pp).goroutines_created += 1;
    (*gp).tracking_seq = cheaprand(mp) as u8;
    const BATCH: u64 = 16;
    if (*pp).goidcache == (*pp).goidcacheend {
        (*pp).goidcache = sched().goidgen.fetch_add(BATCH, SeqCst) + 1;
        (*pp).goidcacheend = (*pp).goidcache + BATCH;
    }
    (*gp).goid = (*pp).goidcache;
    (*pp).goidcache += 1;
    (*gp).fips_only_bypass = (*callergp).fips_only_bypass;
    (*gp).dit_wanted = (*callergp).dit_wanted;
    casgstatus(gp, Gdead, status);
    releasem(mp);
    gp
}
/// rt_go_system, with its return address: the go statement in package runtime.
pub unsafe extern "C" fn newproc_system(f: *const Code, pc: usize) {
    let mp = getm();
    (*mp).locks += 1;
    let gp = newproc1(f, getg(), pc, Grunnable, 0, true);
    runqput((*mp).p, gp, true);
    if MAINSTARTED.load(Relaxed) {
        wakep();
    }
    releasem(mp);
}
/// Creates a goroutine that is waiting (`parked`) or runnable, but in no queue.
#[no_mangle]
pub unsafe extern "C" fn rt_newproc1(f: *const Code, callergp: *mut G, pc: usize, parked: bool, reason: u8) -> *mut G {
    newproc1(f, callergp, pc, if parked { Gwaiting } else { Grunnable }, reason, false)
}
/// Puts a runnable goroutine on the queue of the current P.
#[no_mangle]
pub unsafe extern "C" fn rt_runqput(gp: *mut G, next: bool) {
    runqput((*getm()).p, gp, next);
}
unsafe fn gfput(pp: *mut P, gp: *mut G) {
    stack::shrink(gp);
    let free = &mut (*pp).gfree;
    free.push(gp);
    if free.size >= 64 {
        let s = sched();
        lock(&s.gfree_lock);
        while free.size >= 32 {
            s.gfree.push(free.pop());
        }
        unlock(&s.gfree_lock);
    }
}
unsafe fn gfget(pp: *mut P) -> *mut G {
    let free = &mut (*pp).gfree;
    let s = sched();
    if free.size == 0 && std::ptr::read_volatile(&s.gfree.size) + std::ptr::read_volatile(&s.gfree_clean.size) != 0 {
        lock(&s.gfree_lock);
        // Preferably those whose stacks have memory.
        for from in [&mut s.gfree, &mut s.gfree_clean] {
            while free.size < 32 && from.size > 0 {
                free.push(from.pop());
            }
        }
        unlock(&s.gfree_lock);
    }
    free.pop()
}
/// After a collection: gives back stacks of dead goroutines, if there are many. Not all at once, as
/// each takes a system call.
#[no_mangle]
pub unsafe extern "C" fn rt_free_stacks() {
    const KEEP: i32 = 1000;
    const MAX: i32 = 4096;
    let s = sched();
    let mut list = GList::new();
    lock(&s.gfree_lock);
    while s.gfree.size > KEEP && list.size < MAX {
        list.push(s.gfree.pop());
    }
    s.gfree_busy = list.size;
    unlock(&s.gfree_lock);
    let mut gp = list.head;
    while !gp.is_null() {
        stack::free(gp);
        gp = (*gp).schedlink;
    }
    lock(&s.gfree_lock);
    while list.size > 0 {
        s.gfree_clean.push(list.pop());
    }
    s.gfree_busy = 0;
    unlock(&s.gfree_lock);
}

/// The number of stacks that have memory.
#[no_mangle]
pub unsafe extern "C" fn rt_stacks() -> i64 {
    allglen() as i64 - sched().gfree_clean.size as i64
}
/// Goroutines of the program, or all of them.
pub unsafe fn gcount(system: bool) -> i32 {
    let s = sched();
    let mut n = allglen() as i32 - s.gfree.size - s.gfree_clean.size - s.gfree_busy;
    if !system {
        n -= sched().ngsys.load(SeqCst);
    }
    n -= each_p().map(|pp| (*pp).gfree.size).sum::<i32>();
    n.max(1)
}
#[no_mangle]
pub unsafe extern "C" fn rt_gcount(system: bool) -> i64 {
    gcount(system) as i64
}
/// Threads, and goroutines created, running, runnable, in system calls, and all of them. The numbers are
/// approximate. Oracle: (*schedStatsAggregate).compute.
#[no_mangle]
pub unsafe extern "C" fn rt_sched_stats(out: *mut [u64; 6]) {
    let s = sched();
    lock(&s.lock);
    let (mut created, mut running, mut runnable, mut syscalls) = (s.goroutines_created, 0, s.runq.size as u64, 0);
    for pp in active_ps() {
        created += (*pp).goroutines_created;
        if status(pp) == Prunning {
            if let Some(t) = SyscallingThread::block(pp) {
                t.resume();
                syscalls += 1;
            } else {
                running += 1;
            }
        }
        runnable += (*pp).runqtail.load(SeqCst).wrapping_sub((*pp).runqhead.load(SeqCst)) as u64;
        runnable += !(*pp).runnext.load(SeqCst).is_null() as u64;
    }
    syscalls += s.ngsyscall_no_p.load(SeqCst).max(0) as u64;
    *out = [(mcount() - crate::cgo::extra_ms()) as u64, created, running, runnable, syscalls, gcount(true) as u64];
    unlock(&s.lock);
}
/// Threads that have been created and not ended.
#[no_mangle]
pub unsafe extern "C" fn rt_threads() -> i64 {
    mcount() as i64
}
#[no_mangle]
pub unsafe extern "C" fn rt_set_max_threads(n: i64) -> i64 {
    lock(&sched().lock);
    let old = sched().maxmcount;
    sched().maxmcount = n.min(i32::MAX as i64) as i32;
    checkmcount();
    unlock(&sched().lock);
    old as i64
}

// ---- processors, continued

/// Changes the number of processors. `sched.lock` is held and the world stopped. Returns a list of
/// Ps with local work, with the M to run them in `m` if there is one.
unsafe fn procresize(nprocs: i32) -> *mut P {
    let old = gomaxprocs();
    let now = nanotime();
    let s = sched();
    if s.procresizetime != 0 {
        s.totaltime += old as i64 * (now - s.procresizetime);
    }
    s.procresizetime = now;
    lock(&ALLPLOCK);
    for i in rt_allp.cap as usize..nprocs as usize {
        let layout = std::alloc::Layout::new::<P>();
        *rt_allp.ptr.cast::<*mut P>().add(i) = std::alloc::alloc_zeroed(layout).cast();
        rt_allp.cap = i as i64 + 1;
    }
    unlock(&ALLPLOCK);
    for i in old..nprocs {
        let pp = allp(i as usize);
        (*pp).id = i;
        (*pp).status.store(Pgcstop, SeqCst);
        (*pp).sudogcache = Slice { ptr: addr_of_mut!((*pp).sudogbuf).cast(), len: 0, cap: 128 };
        (hooks().proc_init)(pp, i);
        TIMERP_MASK.set(i);
        IDLEP_MASK.clear(i);
    }
    let mp = getm();
    let mine = (*mp).p;
    if !mine.is_null() && (*mine).id < nprocs {
        (*mine).status.store(Prunning, SeqCst);
        (hooks().acquirep)(mine);
    } else {
        // It is destroyed below; take the first one.
        if !mine.is_null() {
            (*mine).m = null_mut();
        }
        (*mp).p = null_mut();
        let pp = allp(0);
        (*pp).m = null_mut();
        (*pp).status.store(Pidle, SeqCst);
        acquirep(pp);
    }
    for i in nprocs..old {
        destroy(allp(i as usize));
    }
    lock(&ALLPLOCK);
    rt_allp.len = nprocs as i64;
    rt_gomaxprocs_now.store(nprocs, SeqCst);
    unlock(&ALLPLOCK);
    let mut runnable: *mut P = null_mut();
    let mut idle: *mut P = null_mut();
    for i in (0..nprocs as usize).rev() {
        let pp = allp(i);
        if pp == (*mp).p {
            continue;
        }
        (*pp).status.store(Pidle, SeqCst);
        if runqempty(pp) {
            (*pp).link = idle;
            idle = pp;
            continue;
        }
        // Prefer the M that had it.
        let mut m = mget_specific((*pp).oldm);
        if m.is_null() {
            m = mget();
        }
        (*pp).m = m;
        (*pp).link = runnable;
        runnable = pp;
    }
    // Assign GC workers to remaining idle Ps. This is one of the two places where they are scheduled, see
    // procresize in the oracle.
    while gc::blacken_enabled() && !idle.is_null() && (hooks().assign_gc_worker)(idle, now) {
        let pp = idle;
        idle = (*pp).link;
        (*pp).m = mget();
        (*pp).link = runnable;
        runnable = pp;
    }
    // Any remaining Ps are truly idle.
    while !idle.is_null() {
        let pp = idle;
        idle = (*pp).link;
        pidleput(pp, now);
    }
    StealOrder::reset(nprocs as u32);
    (hooks().procs_resized)(old, nprocs, now);
    runnable
}
/// Its timers, goroutines and sudogs go elsewhere. The structure may be used again.
unsafe fn destroy(pp: *mut P) {
    loop {
        let (h, t) = ((*pp).runqhead.load(SeqCst), (*pp).runqtail.load(SeqCst));
        if h == t {
            break;
        }
        (*pp).runqtail.store(t - 1, SeqCst);
        sched().runq.push((*pp).runq[(t - 1) as usize % RUNQ].load(SeqCst));
    }
    let next = (*pp).runnext.swap(null_mut(), SeqCst);
    if !next.is_null() {
        sched().runq.push(next);
    }
    if (*pp).timers.heap.len > 0 {
        (program().hooks.take_timers)(addr_of_mut!((*(*getm()).p).timers).cast(), addr_of_mut!((*pp).timers).cast());
    }
    (*pp).sudogbuf = [null_mut(); 128];
    (*pp).sudogcache.len = 0;
    lock(&sched().gfree_lock);
    loop {
        let gp = (*pp).gfree.pop();
        if gp.is_null() {
            break;
        }
        sched().gfree.push(gp);
    }
    unlock(&sched().gfree_lock);
    (hooks().proc_destroy)(pp);
    sched().goroutines_created += std::mem::take(&mut (*pp).goroutines_created);
    (*pp).status.store(Pdead, SeqCst);
}

/// Associates `pp` and the current M.
unsafe fn acquirep(pp: *mut P) {
    let mp = getm();
    if !(*mp).p.is_null() || !(*pp).m.is_null() || status(pp) != Pidle {
        throw(&format!("wirep: invalid p state: m->p={:p} p->m={:p} p->status={}", (*mp).p, (*pp).m, status(pp)));
    }
    (*mp).p = pp;
    (*pp).m = mp;
    (*pp).status.store(Prunning, SeqCst);
    (*pp).oldm = mp;
    (hooks().acquirep)(pp);
}
/// Gives back a mark worker that was assigned to `pp` but did not run.
unsafe fn release_next_worker(pp: *mut P) {
    if !(*pp).next_gc_worker.is_null() {
        (hooks().release_next_worker)(pp);
    }
}
unsafe fn releasep() -> *mut P {
    let mp = getm();
    let pp = (*mp).p;
    if pp.is_null() || (*pp).m != mp || status(pp) != Prunning {
        throw("releasep: invalid p state");
    }
    release_next_worker(pp);
    (*mp).p = null_mut();
    (*pp).m = null_mut();
    (*pp).status.store(Pidle, SeqCst);
    pp
}

/// Puts `pp` on the list of idle ones. `sched.lock` is held. Returns the time.
unsafe fn pidleput(pp: *mut P, now: i64) -> i64 {
    if !runqempty(pp) {
        throw("pidleput: P has non-empty run queue");
    }
    if (*pp).timers.len.load(SeqCst) == 0 {
        TIMERP_MASK.clear((*pp).id);
    }
    IDLEP_MASK.set((*pp).id);
    (*pp).link = sched().pidle.load(Relaxed);
    sched().pidle.store(pp, SeqCst);
    sched().npidle.fetch_add(1, SeqCst);
    let now = if now == 0 { nanotime() } else { now };
    (hooks().proc_idle)(pp, now, true);
    now
}
unsafe fn pidleget(mut now: i64) -> (*mut P, i64) {
    let pp = sched().pidle.load(Relaxed);
    if !pp.is_null() {
        // The timer may get work at any time now.
        TIMERP_MASK.set((*pp).id);
        IDLEP_MASK.clear((*pp).id);
        sched().pidle.store((*pp).link, SeqCst);
        sched().npidle.fetch_sub(1, SeqCst);
        if now == 0 {
            now = nanotime();
        }
        (hooks().proc_idle)(pp, now, false);
    }
    (pp, now)
}
/// For callers that have found work: if there is no idle P, the next M that becomes idle must look
/// for work before it stops.
unsafe fn pidleget_spinning(now: i64) -> (*mut P, i64) {
    let r = pidleget(now);
    if r.0.is_null() {
        sched().needspinning.store(1, SeqCst);
    }
    r
}

unsafe fn mput(mp: *mut M) {
    (*mp).schedlink = sched().midle;
    sched().midle = mp;
    sched().nmidle += 1;
    checkdead();
}
unsafe fn mget() -> *mut M {
    let mp = sched().midle;
    if !mp.is_null() {
        sched().midle = (*mp).schedlink;
        sched().nmidle -= 1;
    }
    mp
}
/// Takes this one if it is idle.
unsafe fn mget_specific(mp: *mut M) -> *mut M {
    if mp.is_null() {
        return mp;
    }
    let mut link = addr_of_mut!(sched().midle);
    while !(*link).is_null() {
        if *link == mp {
            *link = (*mp).schedlink;
            sched().nmidle -= 1;
            return mp;
        }
        link = addr_of_mut!((**link).schedlink);
    }
    null_mut()
}

unsafe fn incidlelocked(v: i32) {
    lock(&sched().lock);
    sched().nmidlelocked += v;
    if v > 0 {
        checkdead();
    }
    unlock(&sched().lock);
}
/// Reports that no goroutine can ever run again. `sched.lock` is held.
unsafe fn checkdead() {
    // Threads of C code may still call Go.
    if crate::cgo::enabled() || crate::crashing() {
        return;
    }
    let s = sched();
    let run = mcount() - s.nmidle - s.nmidlelocked - s.nmsys;
    if run > 0 {
        return;
    }
    if run < 0 {
        let text = format!("runtime: checkdead: nmidle={} nmidlelocked={} mcount={} nmsys={}\n", s.nmidle, s.nmidlelocked, mcount(), s.nmsys);
        crate::write_stderr(text.as_bytes());
        unlock(&s.lock);
        throw("checkdead: inconsistent counts");
    }
    let mut waiting = 0;
    for_each_g(|gp| {
        let st = readgstatus(gp);
        if !(*gp).system && st != Gdead && st != Gdeadextra {
            if st & !Gscan != Gwaiting {
                dumpgstatus(gp);
                unlock(&s.lock);
                throw("checkdead: runnable g");
            }
            waiting += 1;
        }
    });
    if waiting == 0 {
        unlock(&s.lock);
        crate::symtab::fatal_all("no goroutines (main called runtime.Goexit) - deadlock!");
    }
    // There are no goroutines running, so we can look at the P's.
    if active_ps().any(|pp| (*pp).timers.heap.len > 0) {
        return;
    }
    unlock(&s.lock);
    crate::symtab::fatal_all("all goroutines are asleep - deadlock!");
}

// ---- the monitor

const FORCE_PREEMPT_NS: i64 = 10_000_000;
/// forcegcperiod of the Go part.
const FORCE_GC_PERIOD: i64 = 2 * 60 * 1_000_000_000;

/// Runs on an M without a P: polls the network, takes processors from threads in long system calls
/// and preempts goroutines that run for a long time.
unsafe extern "C" fn sysmon() {
    let s = sched();
    lock(&s.lock);
    s.nmsys += 1;
    checkdead();
    unlock(&s.lock);
    let (mut idle, mut delay, mut last_update, mut last_trace) = (0, 0, 0, 0);
    let tracing = || if SCHEDTRACE[0].is_null() { 0 } else { *SCHEDTRACE[0] as i64 * 1_000_000 };
    loop {
        if idle == 0 {
            delay = 20;
        } else if idle > 50 {
            delay *= 2;
        }
        delay = delay.min(10_000);
        rt_usleep(delay);
        let mut now = nanotime();
        if tracing() <= 0 && (s.gcwaiting.load(SeqCst) || s.npidle.load(SeqCst) == gomaxprocs()) {
            lock(&s.lock);
            if s.gcwaiting.load(SeqCst) || s.npidle.load(SeqCst) == gomaxprocs() {
                let next = time_sleep_until();
                if next > now {
                    s.sysmonwait.store(true, SeqCst);
                    unlock(&s.lock);
                    let sleep = (next - now).min(FORCE_GC_PERIOD / 2);
                    let woken = notetsleep(&s.sysmonnote, sleep);
                    lock(&s.lock);
                    s.sysmonwait.store(false, SeqCst);
                    noteclear(&s.sysmonnote);
                    if woken {
                        (idle, delay) = (0, 20);
                    }
                }
            }
            unlock(&s.lock);
            now = nanotime();
        }
        // Poll network if not polled for more than 10ms.
        let lastpoll = s.lastpoll.load(SeqCst);
        if netpoll::inited() && lastpoll != 0 && lastpoll + FORCE_PREEMPT_NS < now {
            let _ = s.lastpoll.compare_exchange(lastpoll, now, SeqCst, SeqCst);
            let (mut list, delta) = netpoll(0);
            if !list.head.is_null() {
                // Pretend that one more M is running, or checkdead might report a deadlock while
                // the goroutines are only here.
                incidlelocked(-1);
                injectglist(&mut list);
                incidlelocked(1);
                netpoll::adjust_waiters(delta);
            }
        }
        // The limits of the container may change.
        if last_update + 1_000_000_000 <= now && UPDATE_MAXPROCS.load(SeqCst) {
            last_update = now;
            wake_helper(&MAXPROCS_G);
        }
        if retake(now) != 0 {
            idle = 0;
        } else {
            idle += 1;
        }
        if (hooks().sysmon)(now) {
            wake_helper(&FORCEGC_G);
        }
        if tracing() > 0 && last_trace + tracing() <= now {
            last_trace = now;
            schedtrace(*SCHEDTRACE[1] > 0);
        }
    }
}
/// System goroutines that wait in rt_helper_park until sysmon wakes them: they force a
/// collection, or look whether GOMAXPROCS should change.
static FORCEGC_G: AtomicPtr<G> = AtomicPtr::new(null_mut());
static MAXPROCS_G: AtomicPtr<G> = AtomicPtr::new(null_mut());
static UPDATE_MAXPROCS: AtomicBool = AtomicBool::new(false);

unsafe fn wake_helper(g: &AtomicPtr<G>) {
    let gp = g.swap(null_mut(), SeqCst);
    if !gp.is_null() {
        let mut list = GList::new();
        list.push(gp);
        incidlelocked(-1);
        injectglist(&mut list);
        incidlelocked(1);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_helper_park(which: usize, reason: u8) {
    unsafe extern "C" fn commit(gp: *mut G, which: usize) -> usize {
        [&FORCEGC_G, &MAXPROCS_G][which].store(gp, SeqCst);
        1
    }
    static COMMIT: unsafe extern "C" fn(*mut G, usize) -> usize = commit;
    if which == 1 {
        UPDATE_MAXPROCS.store(true, SeqCst);
    }
    rt_gopark(addr_of!(COMMIT).cast(), which as *mut u8, reason);
}

unsafe fn retake(now: i64) -> u32 {
    let mut n = 0;
    let mut i = 0;
    lock(&ALLPLOCK);
    // GOMAXPROCS can change whenever the lock is released.
    while i < gomaxprocs() as usize {
        let pp = allp(i);
        i += 1;
        if status(pp) != Prunning {
            continue;
        }
        let pd = &mut (*pp).sysmontick;
        let tick = std::ptr::read_volatile(&(*pp).schedtick);
        let mut sysretake = false;
        if pd.schedtick != tick {
            (pd.schedtick, pd.schedwhen) = (tick, now);
        } else if pd.schedwhen + FORCE_PREEMPT_NS <= now {
            preemptone(pp);
            // If pp is in a syscall, preemptone doesn't work.
            sysretake = true;
        }
        unlock(&ALLPLOCK);
        // Pretend that one more M is running: the one whose P is taken may leave its system call,
        // and find no work.
        incidlelocked(-1);
        if let Some(t) = SyscallingThread::block(pp) {
            let tick = std::ptr::read_volatile(&(*pp).syscalltick);
            let mut keep = false;
            if !sysretake && pd.syscalltick != tick {
                (pd.syscalltick, pd.syscallwhen) = (tick, now);
                keep = true;
            } else if runqempty(pp) && sched().nmspinning.load(SeqCst) + sched().npidle.load(SeqCst) > 0 && pd.syscallwhen + FORCE_PREEMPT_NS > now {
                // There is no other work to do. But sysmon should sleep at some time.
                keep = true;
            }
            if keep {
                t.resume();
            } else {
                t.release_p(Pidle);
                t.resume();
                n += 1;
                handoffp(pp);
            }
        }
        incidlelocked(1);
        lock(&ALLPLOCK);
    }
    unlock(&ALLPLOCK);
    n
}

/// Prints the state of the scheduler, for GODEBUG=schedtrace=X and scheddetail=1. Does not take
/// `sched.lock`, as the numbers are only informative.
pub unsafe fn schedtrace(detailed: bool) {
    use std::fmt::Write;
    static mut START: i64 = 0;
    let now = nanotime();
    if START == 0 {
        START = now;
    }
    let s = sched();
    let mut out = format!(
        "SCHED {}ms: gomaxprocs={} idleprocs={} threads={} spinningthreads={} needspinning={} idlethreads={} runqueue={}",
        (now - START) / 1_000_000, gomaxprocs(), s.npidle.load(SeqCst), mcount(), s.nmspinning.load(SeqCst), s.needspinning.load(SeqCst),
        s.nmidle, s.runq.size
    );
    let queued = |pp: *const P| (*pp).runqtail.load(SeqCst).wrapping_sub((*pp).runqhead.load(SeqCst));
    if !detailed {
        let list = |f: &dyn Fn(*const P) -> u32| active_ps().map(|pp| f(pp).to_string()).collect::<Vec<_>>().join(" ");
        let _ = writeln!(out, " [ {} ] schedticks=[ {} ]", list(&queued), list(&|pp| (*pp).schedtick));
        return crate::write_stderr(out.as_bytes());
    }
    let _ = writeln!(
        out, " gcwaiting={} nmidlelocked={} stopwait={} sysmonwait={}",
        s.gcwaiting.load(SeqCst), s.nmidlelocked, s.stopwait, s.sysmonwait.load(SeqCst)
    );
    let mid = |mp: *const M| if mp.is_null() { "nil".to_string() } else { (*mp).id.to_string() };
    let gid = |gp: *const G| if gp.is_null() { "nil".to_string() } else { (*gp).goid.to_string() };
    for pp in active_ps() {
        let p = &*pp;
        let _ = writeln!(
            out, "  P{}: status={} schedtick={} syscalltick={} m={} runqsize={} gfreecnt={} timerslen={}",
            p.id, status(pp), p.schedtick, p.syscalltick, mid(p.m), queued(pp), p.gfree.size, p.timers.heap.len
        );
    }
    let mut mp = rt_allm;
    while !mp.is_null() {
        let m = &*mp;
        let p = if m.p.is_null() { "nil".to_string() } else { (*m.p).id.to_string() };
        let _ = writeln!(
            out, "  M{}: p={p} curg={} mallocing={} throwing={} preemptoff={} locks={} dying={} spinning={} lockedg={}",
            m.id, gid(m.curg), m.mallocing, m.throwing, String::from_utf8_lossy(crate::bytes(m.preemptoff)), m.locks, m.dying, m.spinning, gid(m.lockedg)
        );
        mp = m.alllink;
    }
    for_each_g(|gp| {
        let _ = writeln!(out, "  G{}: status={}({}) m={} lockedm={}", (*gp).goid, readgstatus(gp), (*gp).waitreason, mid((*gp).m), mid((*gp).lockedm));
    });
    crate::write_stderr(out.as_bytes());
}
/// Settings of GODEBUG, in Go.
static mut SCHEDTRACE: [*const i32; 2] = [null(); 2];
#[no_mangle]
pub unsafe extern "C" fn rt_schedtrace_init(schedtrace: *const i32, scheddetail: *const i32) {
    SCHEDTRACE = [schedtrace, scheddetail];
}

// ---- queues of runnable goroutines

unsafe fn globrunqgetbatch(n: i32, q: &mut GQueue) -> *mut G {
    let runq = &mut sched().runq;
    let n = n.min(runq.size).min(runq.size / gomaxprocs() + 1);
    let gp = runq.pop();
    for _ in 1..n {
        q.push_back(runq.pop());
    }
    gp
}

unsafe fn runqempty(pp: *const P) -> bool {
    // Between the reads of head and runnext, the owner can move a goroutine from one to the other.
    loop {
        let head = (*pp).runqhead.load(SeqCst);
        let tail = (*pp).runqtail.load(SeqCst);
        let next = (*pp).runnext.load(SeqCst);
        if tail == (*pp).runqtail.load(SeqCst) {
            return head == tail && next.is_null();
        }
    }
}
/// Only by the owner of `pp`. With `next`, the goroutine runs next and kicks out the one that would.
unsafe fn runqput(pp: *mut P, mut gp: *mut G, next: bool) {
    if next {
        gp = (*pp).runnext.swap(gp, SeqCst);
        if gp.is_null() {
            return;
        }
    }
    loop {
        let h = (*pp).runqhead.load(Acquire);
        let t = (*pp).runqtail.load(Relaxed);
        if t.wrapping_sub(h) < RUNQ as u32 {
            (*pp).runq[t as usize % RUNQ].store(gp, Relaxed);
            (*pp).runqtail.store(t.wrapping_add(1), Release);
            return;
        }
        // Move half of the queue to the global one.
        let n = RUNQ as u32 / 2;
        let mut batch = [null_mut(); RUNQ / 2];
        for (i, b) in batch.iter_mut().enumerate() {
            *b = (*pp).runq[h.wrapping_add(i as u32) as usize % RUNQ].load(Relaxed);
        }
        if (*pp).runqhead.compare_exchange(h, h.wrapping_add(n), Release, Relaxed).is_err() {
            continue;
        }
        let mut q = GQueue::new();
        batch.into_iter().for_each(|g| q.push_back(g));
        q.push_back(gp);
        lock(&sched().lock);
        sched().runq.push_back_all(q);
        unlock(&sched().lock);
        return;
    }
}
/// As many as there is room for.
unsafe fn runqputbatch(pp: *mut P, q: &mut GQueue) {
    let h = (*pp).runqhead.load(Acquire);
    let mut t = (*pp).runqtail.load(Relaxed);
    while !q.empty() && t.wrapping_sub(h) < RUNQ as u32 {
        (*pp).runq[t as usize % RUNQ].store(q.pop(), Relaxed);
        t = t.wrapping_add(1);
    }
    (*pp).runqtail.store(t, Release);
}
/// Only by the owner of `pp`. Returns also whether the goroutine inherits the time slice.
unsafe fn runqget(pp: *mut P) -> (*mut G, bool) {
    // Only the owner sets runnext, others only clear it.
    if !(*pp).runnext.load(Relaxed).is_null() {
        let next = (*pp).runnext.swap(null_mut(), SeqCst);
        if !next.is_null() {
            return (next, true);
        }
    }
    loop {
        let h = (*pp).runqhead.load(Acquire);
        if (*pp).runqtail.load(Relaxed) == h {
            return (null_mut(), false);
        }
        let gp = (*pp).runq[h as usize % RUNQ].load(Relaxed);
        if (*pp).runqhead.compare_exchange(h, h.wrapping_add(1), Release, Relaxed).is_ok() {
            return (gp, false);
        }
    }
}
/// Takes half of the goroutines of `p2` and returns one of them.
unsafe fn runqsteal(pp: *mut P, p2: *mut P, steal_next: bool) -> *mut G {
    let t = (*pp).runqtail.load(Relaxed);
    let n = runqgrab(p2, &(*pp).runq, t, steal_next);
    if n == 0 {
        return null_mut();
    }
    let gp = (*pp).runq[t.wrapping_add(n - 1) as usize % RUNQ].load(Relaxed);
    (*pp).runqtail.store(t.wrapping_add(n - 1), Release);
    gp
}
unsafe fn runqgrab(pp: *mut P, batch: &[AtomicPtr<G>; RUNQ], head: u32, steal_next: bool) -> u32 {
    loop {
        let h = (*pp).runqhead.load(Acquire);
        let t = (*pp).runqtail.load(Acquire);
        let n = t.wrapping_sub(h);
        let n = n - n / 2;
        if n == 0 {
            if steal_next {
                let next = (*pp).runnext.load(SeqCst);
                if !next.is_null() {
                    if status(pp) == Prunning {
                        // Sleep to ensure that pp isn't about to run the g we are about to steal.
                        // The important use case here is when the g running on pp ready()s another g
                        // and then almost immediately blocks.
                        let mp = std::ptr::read_volatile(&(*pp).m);
                        if !mp.is_null() {
                            let gp = std::ptr::read_volatile(&(*mp).curg);
                            if gp.is_null() || readgstatus(gp) & !Gscan != Gsyscall {
                                rt_usleep(3);
                            }
                        }
                    }
                    if (*pp).runnext.compare_exchange(next, null_mut(), SeqCst, SeqCst).is_err() {
                        continue;
                    }
                    batch[head as usize % RUNQ].store(next, Relaxed);
                    return 1;
                }
            }
            return 0;
        }
        if n > RUNQ as u32 / 2 {
            continue; // read inconsistent h and t
        }
        for i in 0..n {
            let gp = (*pp).runq[h.wrapping_add(i) as usize % RUNQ].load(Relaxed);
            batch[head.wrapping_add(i) as usize % RUNQ].store(gp, Relaxed);
        }
        if (*pp).runqhead.compare_exchange(h, h.wrapping_add(n), Release, Relaxed).is_ok() {
            return n;
        }
    }
}

unsafe fn cheaprand(mp: *mut M) -> u32 {
    (*mp).cheaprand = (*mp).cheaprand.wrapping_add(0x53c5ca59);
    let r = (*mp).cheaprand as u64 * ((*mp).cheaprand ^ 0x74743c1b) as u64;
    (r >> 32) as u32 ^ r as u32
}
/// Visits all Ps in an order that depends on a random number: steps of a size that has no common
/// divisor with their number. Oracle: randomOrder.
struct StealOrder {
    i: u32,
    count: u32,
    pos: u32,
    inc: u32,
}
static mut COPRIMES: Vec<u32> = Vec::new();
impl StealOrder {
    unsafe fn reset(count: u32) {
        let gcd = |mut a: u32, mut b: u32| {
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a
        };
        // The scheduler is stopped, or starting.
        COPRIMES = (1..=count).filter(|i| gcd(*i, count) == 1).collect();
    }
    unsafe fn start(i: u32) -> StealOrder {
        let (count, coprimes) = (gomaxprocs() as u32, &*addr_of!(COPRIMES));
        StealOrder { i: 0, count, pos: i % count, inc: coprimes[(i / count) as usize % coprimes.len()] }
    }
    fn next(&mut self) -> Option<usize> {
        if self.i == self.count {
            return None;
        }
        let pos = self.pos;
        self.i += 1;
        self.pos = (self.pos + self.inc) % self.count;
        Some(pos as usize)
    }
}

// ---- start

extern "C" fn main_start() {
    unsafe {
        MAINSTARTED.store(true, SeqCst);
        newm(Some(sysmon), null_mut(), -1);
        (hooks().main)(program().start)
    }
}

/// Oracle: schedinit, rt0_go. Most of it is in rtSchedinit.
pub unsafe fn run_main() -> ! {
    ALLGS = gc::reserve(size_of::<G>() * stack::max()).cast();
    rt_allgs = Slice { ptr: gc::reserve(8 * stack::max()).cast(), len: 0, cap: stack::max() as i64 };
    rt_allp.ptr = gc::reserve(MAX_PROCS * 8).cast();
    let mp = allocm(None, -1);
    M0 = mp;
    libc::pthread_sigmask(libc::SIG_SETMASK, null(), addr_of_mut!(INIT_SIGMASK));
    (*mp).sigmask = INIT_SIGMASK;
    set_g0_stack(mp);
    setg((*mp).g0);
    minit(mp);
    let (argc, argv) = crate::ARGS;
    let procs = (hooks().schedinit)(argc, argv);
    sched().lastpoll.store(nanotime(), SeqCst);
    lock(&sched().lock);
    procresize(procs.min(MAX_PROCS as i32));
    unlock(&sched().lock);
    static MAIN: extern "C" fn() = main_start;
    newproc(addr_of!(MAIN).cast(), 0);
    rt_mstart((*mp).g0, addr_of_mut!((*mp).base));
    // Only m0 comes here, if its goroutine has ended while locked to it.
    mexit(mp);
    std::process::abort()
}

/// An M for a thread of C code, locked to a goroutine whose stack is empty. May run on a thread that
/// the runtime does not know. Oracle: oneNewExtraM.
pub unsafe fn new_extra_m() -> *mut M {
    let mp = allocm(None, -1);
    let gp = malg();
    // As rt_asmcgocall leaves it; the walk over the stack ends here.
    let sp = (*gp).stack.hi - 32 - size_of::<Saved>();
    std::ptr::write_bytes(sp as *mut Saved, 0, 1);
    (*gp).sched.sp = sp;
    (*gp).syscallsp = sp;
    (*gp).m = mp;
    (*mp).curg = gp;
    (*mp).isextra = true;
    (*mp).rand_init = false;
    (*mp).locked_int += 1;
    (*mp).lockedg = gp;
    (*gp).lockedm = mp;
    (*gp).goid = sched().goidgen.fetch_add(1, SeqCst) + 1;
    casgstatus(gp, Gdead, Gdeadextra);
    sched().ngsys.fetch_add(1, SeqCst);
    mp
}

// ---- services for Go code

/// Locks the current goroutine to its thread, or unlocks it. The counts are kept in Go.
#[no_mangle]
pub unsafe extern "C" fn rt_lock_thread(on: bool) {
    let gp = getg();
    let mp = (*gp).m;
    ((*mp).lockedg, (*gp).lockedm) = if on { (gp, mp) } else { (null_mut(), null_mut()) };
}
/// Changes GOMAXPROCS when the world, which is stopped, starts again. `custom` if the user wants so,
/// which keeps it from being adapted.
#[no_mangle]
pub unsafe extern "C" fn rt_set_newprocs(n: i64, custom: bool) {
    NEWPROCS = n.min(MAX_PROCS as i64) as i32;
    sched().custom_gomaxprocs = custom;
}
#[no_mangle]
pub unsafe extern "C" fn rt_set_custom_gomaxprocs(custom: bool) {
    sched().custom_gomaxprocs = custom;
}
#[no_mangle]
pub unsafe extern "C" fn rt_gomaxprocs() -> i64 {
    gomaxprocs() as i64
}
#[no_mangle]
pub unsafe extern "C" fn rt_custom_gomaxprocs() -> bool {
    std::ptr::read_volatile(&sched().custom_gomaxprocs)
}
/// Spinning is worth it if there are several processors, at least one other running P, and no
/// goroutine waits for this one. Oracle: sync_runtime_canSpin.
#[no_mangle]
pub unsafe extern "C" fn rt_can_spin() -> bool {
    let s = sched();
    gomaxprocs() > s.npidle.load(Relaxed) + s.nmspinning.load(Relaxed) + 1 && runqempty((*getm()).p)
}
#[no_mangle]
pub unsafe extern "C" fn rt_wakep() {
    wakep()
}

#[cfg(test)]
mod tests {
    //! Oracle: RunSchedLocalQueueTest and the like in export_test.go.
    use super::*;

    fn p() -> *mut P {
        Box::leak(Box::new(unsafe { std::mem::zeroed() }))
    }
    fn gs(n: usize) -> Vec<*mut G> {
        (0..n).map(|_| Box::leak(Box::new(unsafe { std::mem::zeroed::<G>() })) as *mut G).collect()
    }

    #[test]
    fn local_queue() {
        let (pp, gs) = (p(), gs(RUNQ));
        for i in 0..RUNQ {
            unsafe {
                assert!(runqget(pp).0.is_null());
                gs[..i].iter().for_each(|gp| runqput(pp, *gp, false));
                gs[..i].iter().for_each(|gp| assert_eq!(runqget(pp).0, *gp));
                assert!(runqempty(pp));
            }
        }
    }
    #[test]
    fn steal() {
        for i in 0..RUNQ {
            let (p1, p2, gs) = (p(), p(), gs(i));
            let mut seen = std::collections::HashSet::new();
            unsafe {
                gs.iter().for_each(|gp| runqput(p1, *gp, false));
                let gp = runqsteal(p2, p1, true);
                let mut stolen = 0;
                if !gp.is_null() {
                    (stolen, _) = (1, seen.insert(gp));
                }
                let mut rest = [0, 0];
                for (pp, n) in [p1, p2].into_iter().zip(&mut rest) {
                    loop {
                        let gp = runqget(pp).0;
                        if gp.is_null() {
                            break;
                        }
                        assert!(seen.insert(gp));
                        *n += 1;
                    }
                }
                assert_eq!((seen.len(), stolen + rest[1]), (i, i - i / 2));
            }
        }
    }
    /// A queue with runnext is never seen empty while the owner exchanges it.
    #[test]
    fn empty_is_consistent() {
        let (pp, gs) = (p() as usize, gs(2));
        unsafe { runqput(pp as *mut P, gs[0], false) };
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let seen = done.clone();
        let t = std::thread::spawn(move || {
            while !seen.load(SeqCst) {
                assert!(unsafe { !runqempty(pp as *mut P) });
            }
        });
        for _ in 0..100_000 {
            unsafe {
                runqput(pp as *mut P, gs[1], true);
                assert_eq!(runqget(pp as *mut P).0, gs[1]);
            }
        }
        done.store(true, SeqCst);
        t.join().unwrap();
    }
    #[test]
    fn steal_order_visits_all() {
        let old = rt_gomaxprocs_now.load(SeqCst);
        for procs in 1..=64 {
            rt_gomaxprocs_now.store(procs, SeqCst);
            unsafe { StealOrder::reset(procs as u32) };
            for start in 0..2 * procs as u32 * procs as u32 {
                let mut order = unsafe { StealOrder::start(start) };
                let mut seen = [false; 64];
                while let Some(i) = order.next() {
                    assert!(!std::mem::replace(&mut seen[i], true));
                }
                assert_eq!(seen.iter().filter(|s| **s).count(), procs as usize);
            }
        }
        rt_gomaxprocs_now.store(old, SeqCst);
    }
}
