//! CPU profiles (design/o4/08-compatibility.md, D). Oracle: cpuprof.go, sigprof in proc.go, setThreadCPUProfiler in os_linux.go.
//!
//! Each thread that runs Go code has a timer of its CPU time, which sends it SIGPROF. The handler walks the frame pointers of
//! the interrupted code and puts the physical addresses into a ring, which lives in a Go global (overlay/runtime/cpuprof_dyigo.go)
//! so that the collector sees the labels in it. The reader of runtime/pprof takes the samples out, turns them into the
//! addresses that runtime.Callers gives, and writes them to the official profBuf, which has one writer at a time.

use crate::asm::getg;
use crate::runtime2::*;
use crate::symtab;
use std::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

/// Physical frames per sample, as gc's maxCPUProfStack.
pub const DEPTH: usize = 64;

/// type cpuSample in overlay/runtime/cpuprof_dyigo.go.
#[repr(C)]
pub struct Sample {
    seq: AtomicU64,
    time: i64,
    n: u32,
    /// The first `ncgo` addresses are kept as they are: of C code, from the traceback function of SetCgoTraceback, or the
    /// interrupted address in code without Go frames.
    ncgo: u32,
    /// Is the first Go address that of the interrupted instruction rather than a return address?
    trap: u32,
    _pad: u32,
    tag: *mut u8,
    pcs: [usize; DEPTH],
}

static RING: AtomicPtr<Sample> = AtomicPtr::new(std::ptr::null_mut());
static MASK: AtomicUsize = AtomicUsize::new(0);
/// The next position to write; the next to read is only known to the reader, which holds cpuprof.lock.
static ENQ: AtomicU64 = AtomicU64::new(0);
static mut DEQ: u64 = 0;
/// Samples per second, 0 if off.
static HZ: AtomicI32 = AtomicI32::new(0);
/// Handlers that are running, which a stop waits for.
static ACTIVE: AtomicI32 = AtomicI32::new(0);
/// Samples lost because the ring was full.
static LOST: AtomicU64 = AtomicU64::new(0);
/// Futex word on which the reader waits.
pub static NOTIFY: AtomicU32 = AtomicU32::new(0);
/// Addresses of runtime._System and runtime._ExternalCode, plus one, for samples without Go frames.
static SYSTEM: AtomicUsize = AtomicUsize::new(0);
static EXTERNAL: AtomicUsize = AtomicUsize::new(0);

#[no_mangle]
pub unsafe extern "C" fn rt_cpuprof_init(ring: *mut Sample, n: usize, system: usize, external: usize) {
    assert!(n.is_power_of_two());
    for i in 0..n {
        (*ring.add(i)).seq.store(i as u64, Relaxed);
    }
    MASK.store(n - 1, Relaxed);
    SYSTEM.store(system, Relaxed);
    EXTERNAL.store(external, Relaxed);
    RING.store(ring, Release);
}

/// Starts (hz > 0) or stops profiling. A stop returns when no handler is running any more.
#[no_mangle]
pub unsafe extern "C" fn rt_set_cpu_profile_rate(hz: i32) {
    HZ.store(hz, SeqCst);
    // For threads of C code, which have no timer of their own (setProcessCPUProfiler).
    let t = if hz > 0 { libc::timeval { tv_sec: 0, tv_usec: 1_000_000 / hz as i64 } } else { libc::timeval { tv_sec: 0, tv_usec: 0 } };
    let it = libc::itimerval { it_interval: t, it_value: t };
    libc::setitimer(libc::ITIMER_PROF, &it, std::ptr::null_mut());
    let g = getg();
    if !g.is_null() {
        sync_thread((*g).m);
    }
    if hz == 0 {
        while ACTIVE.load(SeqCst) != 0 {
            libc::sched_yield();
        }
    }
}

/// struct sigevent of the kernel with SIGEV_THREAD_ID, which libc does not spell out for Linux.
#[repr(C)]
struct SigEvent {
    value: usize,
    signo: i32,
    notify: i32,
    tid: i32,
    _pad: [i32; 11],
}
const SIGEV_THREAD_ID: i32 = 4;
const CLOCK_THREAD_CPUTIME_ID: libc::clockid_t = 3;

/// Gives the thread of `mp` a timer for the current rate, if it does not have one yet. Called when an M starts to run a
/// goroutine, as gc's execute does.
pub unsafe fn sync_thread(mp: *mut M) {
    let hz = HZ.load(Relaxed);
    if (*mp).profilehz == hz {
        return;
    }
    if (*mp).prof_timer_set {
        libc::syscall(libc::SYS_timer_delete, (*mp).prof_timer);
        (*mp).prof_timer_set = false;
    }
    (*mp).profilehz = hz;
    if hz <= 0 {
        return;
    }
    let mut sev: SigEvent = std::mem::zeroed();
    sev.signo = libc::SIGPROF;
    sev.notify = SIGEV_THREAD_ID;
    sev.tid = libc::gettid();
    let mut id: i32 = 0;
    if libc::syscall(libc::SYS_timer_create, CLOCK_THREAD_CPUTIME_ID, &sev, &mut id) != 0 {
        return;
    }
    let ns = 1_000_000_000 / hz as i64;
    let t = libc::timespec { tv_sec: ns / 1_000_000_000, tv_nsec: ns % 1_000_000_000 };
    let its = libc::itimerspec { it_interval: t, it_value: t };
    libc::syscall(libc::SYS_timer_settime, id, 0, &its, std::ptr::null_mut::<libc::itimerspec>());
    (*mp).prof_timer = id;
    (*mp).prof_timer_set = true;
}
/// The thread ends.
pub unsafe fn stop_thread(mp: *mut M) {
    if (*mp).prof_timer_set {
        libc::syscall(libc::SYS_timer_delete, (*mp).prof_timer);
        (*mp).prof_timer_set = false;
    }
}

/// The handler of SIGPROF. It neither locks nor allocates nor reads the debug information. Oracle: sigprof.
pub extern "C" fn prof(_: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    if HZ.load(Relaxed) == 0 {
        return;
    }
    // A thread with a timer of its own counts only its signals, not those of the timer of the process. Oracle: validSIGPROF.
    unsafe {
        let g = getg();
        let own = !g.is_null() && (*(*g).m).prof_timer_set;
        if own != ((*info).si_code == libc::SI_TIMER) {
            return;
        }
    }
    ACTIVE.fetch_add(1, SeqCst);
    if HZ.load(SeqCst) != 0 {
        unsafe { sample(uc) };
    }
    ACTIVE.fetch_sub(1, SeqCst);
}

unsafe fn sample(uc: *mut libc::c_void) {
    let ring = RING.load(Acquire);
    if ring.is_null() {
        return;
    }
    let regs = &(*uc.cast::<libc::ucontext_t>()).uc_mcontext.gregs;
    let (pc, fp) = (regs[libc::REG_RIP as usize] as usize, regs[libc::REG_RBP as usize] as usize);
    let mut pcs = [0usize; DEPTH];
    let (mut n, mut ncgo, mut trap) = (0, 0, 0);
    let mut tag = std::ptr::null_mut();
    let mut push = |n: &mut usize, pc: usize| {
        if *n < DEPTH {
            pcs[*n] = pc;
            *n += 1;
        }
        *n < DEPTH
    };
    let g = getg();
    if g.is_null() {
        // A thread of C code alone: its frames if SetCgoTraceback can tell them. Oracle: sigprofNonGo.
        let mut c = [0usize; 32];
        ncgo = crate::cgo::traceback(0, uc as usize, &mut c, true);
        for p in &c[..ncgo] {
            push(&mut n, *p);
        }
        if ncgo == 0 {
            // The interrupted address as is, for pprof to find in the symbols of the executable.
            push(&mut n, pc);
            push(&mut n, EXTERNAL.load(Relaxed));
            ncgo = 1;
        }
    } else {
        let mp = (*g).m;
        let curg = (*mp).curg;
        if !curg.is_null() {
            tag = (*curg).labels;
        }
        if g != (*mp).g0 && (fp >= (*g).stack.lo && fp < crate::stack::top(g)) {
            // Go code, or code of the runtime on the goroutine's stack.
            trap = 1;
            symtab::walk_physical(g, pc, fp, &mut |p| push(&mut n, p));
        } else if (*mp).incgo && !curg.is_null() {
            // C code called by Go: its frames if SetCgoTraceback can tell them, then the goroutine's.
            let mut c = [0usize; 32];
            ncgo = crate::cgo::traceback(0, uc as usize, &mut c, true);
            for p in &c[..ncgo] {
                push(&mut n, *p);
            }
            if ncgo == 0 {
                push(&mut n, pc);
                push(&mut n, EXTERNAL.load(Relaxed));
                ncgo = 1;
            } else if (*curg).syscallsp != 0 {
                symtab::walk_physical(curg, (*curg).syscallpc, (*curg).syscallbp, &mut |p| push(&mut n, p));
            }
        } else {
            // The scheduler, the collector or other code of the runtime on g0.
            push(&mut n, pc);
            push(&mut n, SYSTEM.load(Relaxed));
            ncgo = 1;
        }
    }
    // Into the ring (Vyukov's bounded queue).
    let mask = MASK.load(Relaxed) as u64;
    let mut pos = ENQ.load(Relaxed);
    let slot = loop {
        let s = &*ring.add((pos & mask) as usize);
        let seq = s.seq.load(Acquire);
        let diff = seq as i64 - pos as i64;
        if diff == 0 {
            match ENQ.compare_exchange_weak(pos, pos + 1, Relaxed, Relaxed) {
                Ok(_) => break s as *const Sample as *mut Sample,
                Err(p) => pos = p,
            }
        } else if diff < 0 {
            LOST.fetch_add(1, Relaxed);
            return;
        } else {
            pos = ENQ.load(Relaxed);
        }
    };
    (*slot).time = crate::os::rt_nanotime();
    (*slot).n = n as u32;
    (*slot).ncgo = ncgo as u32;
    (*slot).trap = trap;
    (*slot).tag = tag;
    (&mut (*slot).pcs)[..n].copy_from_slice(&pcs[..n]);
    (*slot).seq.store(pos + 1, Release);
    if pos & (mask / 2) == mask / 2 && NOTIFY.fetch_add(1, SeqCst) != u32::MAX {
        crate::lock::futexwakeup(&NOTIFY, 1);
    }
}

/// Takes the oldest sample out, with the addresses that runtime.Callers would give, into `out`: their number, or -1 if there
/// is none. Only the reader, which holds cpuprof.lock, calls it.
#[no_mangle]
pub unsafe extern "C" fn rt_cpuprof_take(out: *mut usize, max: usize, tag: *mut *mut u8, time: *mut i64) -> isize {
    let ring = RING.load(Acquire);
    if ring.is_null() {
        return -1;
    }
    let mask = MASK.load(Relaxed) as u64;
    let pos = DEQ;
    let s = &mut *ring.add((pos & mask) as usize);
    if s.seq.load(Acquire) != pos + 1 {
        return -1;
    }
    let (n, ncgo) = (s.n as usize, s.ncgo as usize);
    let out = std::slice::from_raw_parts_mut(out, max);
    let mut k = 0;
    for p in &s.pcs[..ncgo] {
        if k < max {
            out[k] = *p;
            k += 1;
        }
    }
    k += symtab::expand_physical(&s.pcs[ncgo..n], s.trap != 0, &mut out[k..]);
    *tag = s.tag;
    *time = s.time;
    // Cleared, so that each store of a tag overwrites nil (no write barriers; as gc's profBuf).
    s.tag = std::ptr::null_mut();
    s.seq.store(pos + mask + 1, Release);
    DEQ = pos + 1;
    k as isize
}
/// Samples lost since the last call.
#[no_mangle]
pub extern "C" fn rt_cpuprof_lost() -> u64 {
    LOST.swap(0, Relaxed)
}
/// Waits until the handler has put samples into the ring, at most 100 ms.
#[no_mangle]
pub unsafe extern "C" fn rt_cpuprof_wait() {
    let seen = NOTIFY.load(SeqCst);
    crate::lock::futexsleep(&NOTIFY, seen, 100_000_000);
}
