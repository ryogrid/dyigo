//! The structures of the scheduler. Oracle: runtime2.go.
//!
//! The first parts of `G`, `M` and `P` are the types g, m and p of overlay/runtime/runtime2.go;
//! `rt_check_layout` compares them when the program starts. None of these structures is in memory
//! that the collector manages: it scans all of them as roots.

use crate::panic::{DeferFrame, Panic};
use crate::types::{Slice, Str};
use crate::Code;
use std::sync::atomic::*;

/// type mutex
#[repr(C)]
pub struct Mutex {
    pub key: AtomicUsize,
}
impl Mutex {
    pub const fn new() -> Mutex {
        Mutex { key: AtomicUsize::new(0) }
    }
}
/// type note: an event that happens once.
#[repr(C)]
pub struct Note {
    pub key: AtomicU32,
}
impl Note {
    pub const fn new() -> Note {
        Note { key: AtomicU32::new(0) }
    }
}

// Statuses of goroutines.
pub const Gidle: u32 = 0;
pub const Grunnable: u32 = 1;
pub const Grunning: u32 = 2;
pub const Gsyscall: u32 = 3;
pub const Gwaiting: u32 = 4;
pub const Gdead: u32 = 6;
/// Stopped itself for `suspendG`.
pub const Gpreempted: u32 = 9;
/// Belongs to an M for threads of C code that is not in use.
pub const Gdeadextra: u32 = 10;
pub const Gscan: u32 = 0x1000;

// Statuses of processors.
pub const Pidle: u32 = 0;
pub const Prunning: u32 = 1;
pub const Pgcstop: u32 = 3;
pub const Pdead: u32 = 4;

// Some values of waitReason.
pub const WAIT_IO: u8 = 2;
/// Waiting for sync.Mutex.Lock, sync.RWMutex.RLock, sync.RWMutex.Lock (isMutexWait).
pub const WAIT_MUTEX: std::ops::RangeInclusive<u8> = 22..=24;

/// `G::stackguard0` if the goroutine is to be preempted. crates/emit/src/runtime.rs compares with it.
pub const stackPreempt: usize = -1314isize as usize;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Stack {
    pub lo: usize,
    pub hi: usize,
}

/// What `rt_mcall`, `rt_systemstack` and `rt_asmcgocall` push on the stack before they leave it. It
/// ends in a frame record: the saved frame pointer and the return address.
#[repr(C)]
pub struct Saved {
    pub r15: usize,
    pub r14: usize,
    pub r13: usize,
    pub r12: usize,
    pub rbx: usize,
    pub rbp: usize,
    pub pc: usize,
}
/// Offset of the frame record in `Saved`.
pub const SAVED_FP: usize = std::mem::offset_of!(Saved, rbp);

/// Where a goroutine continues: `sp` points to a `Saved`.
#[repr(C)]
pub struct Gobuf {
    pub sp: usize,
}

#[repr(C)]
pub struct G {
    pub stack: Stack,
    /// Compared with the stack pointer by all functions; its copy at fs:0x70 of the thread.
    pub stackguard0: usize,
    pub m: *mut M,
    pub sched: Gobuf,
    pub param: *mut u8,
    pub atomicstatus: AtomicU32,
    pub goid: u64,
    pub schedlink: *mut G,
    /// Approximate time when it became blocked.
    pub waitsince: i64,
    pub waitreason: u8,
    pub preempt: bool,
    pub preempt_stop: bool,
    pub paniconfault: bool,
    pub active_stack_chans: bool,
    pub parking_on_chan: bool,
    pub coroexit: bool,
    pub nocgocallback: bool,
    pub fips_indicator: u8,
    pub fips_only_bypass: bool,
    pub dit_wanted: bool,
    pub lockedm: *mut M,
    pub writebuf: Slice,
    /// Sudogs it is waiting on.
    pub waiting: *mut u8,
    pub labels: *mut u8,
    pub timer: *mut u8,
    pub sleep_when: i64,
    pub select_done: AtomicU32,
    pub coroarg: *mut u8,
    pub bubble: *mut u8,
    pub racectx: usize,

    // For the collector, see there.
    pub gcscandone: bool,
    pub in_mark_assist: bool,
    _flags: [bool; 3],
    _sig: [u32; 2],
    /// Not 0 in system calls: above it, the stack does not change.
    pub syscallsp: usize,
    /// Address of the go statement.
    pub gopc: usize,
    pub startpc: usize,
    pub gc_assist_bytes: i64,
    _valgrind: usize,
    /// What this goroutine has added to the size of stacks that the pacer expects.
    pub scannable: usize,
    _profile: [usize; 2],

    // ---- the rest is for this library only

    pub syscallpc: usize,
    pub syscallbp: usize,
    /// rbx, r12 to r15 at that time.
    pub syscallregs: [usize; 5],
    pub parent_goid: u64,
    /// Is not counted as a goroutine of the program (isSystemGoroutine).
    pub system: bool,
    /// Part of the stack that may be used without asking, see `stack::newstack`.
    pub stack_size: usize,
    /// The overflow segment of the goroutine, if its own slot became too small (crates/rt/src/stack.rs); kept until it ends.
    pub seg: Stack,
    /// What `stack_size` was on the segment when the goroutine last left it.
    pub seg_size: usize,
    /// While the goroutine runs on its segment: its slot, `stack_size` there, and the stack pointer of the frame record
    /// that `__morestack` left in the slot, from which it returns. `seg_ret` is 0 otherwise.
    pub base: Stack,
    pub base_size: usize,
    pub seg_ret: usize,
    /// How often the scheduler has run the goroutine, and that number at the collector's last look at its stack
    /// (`stack::rt_shrink_stack`).
    pub runs: u32,
    pub scan_runs: u32,
    /// Signal, code, address and pc of the fault that raised the current panic.
    pub signal: [usize; 4],
    /// The innermost call from C to Go.
    pub callback: *mut crate::cgo::Callback,
    pub frame: *mut DeferFrame,
    pub panics: *mut Panic,
    /// Handshake of `recover`, see panic.rs.
    pub armed: bool,
    pub callee: *const u8,
    /// For statistics, see `proc::track`.
    pub tracking: bool,
    pub tracking_seq: u8,
    pub tracking_stamp: i64,
    pub runnable_time: i64,
}

#[repr(C)]
pub struct M {
    /// Runs the scheduler and C code, on the stack of the thread.
    pub g0: *mut G,
    pub curg: *mut G,
    /// Null if it is not executing Go code.
    pub p: *mut P,
    pub nextp: *mut P,
    /// The processor before the current system call.
    pub oldp: *mut P,
    pub id: i64,
    pub mallocing: i32,
    pub throwing: u32,
    pub locks: i32,
    pub dying: i32,
    /// If not empty, curg is not preempted.
    pub preemptoff: Str,
    pub printlock: i8,
    pub traceback: u8,
    pub dit_enabled: bool,
    pub incgo: bool,
    pub isextra: bool,
    pub spinning: bool,
    /// Calls to C in progress.
    pub ncgo: i32,
    /// By LockOSThread.
    pub locked_ext: u32,
    /// By the runtime.
    pub locked_int: u32,
    pub lockedg: *mut G,
    pub waitunlockf: *const Code,
    pub waitlock: *mut u8,
    pub cheaprand: u32,
    pub cheaprand64: u64,
    pub chacha8: [u64; 38],

    _gsignal: *mut G,
    pub preempt_gen: AtomicU32,
    pub alllink: *mut M,
    /// mLockProfile, profStack and createstack of the Go part.
    pub profile: [usize; 7 + 3 + 32],

    // ---- the rest is for this library only

    pub mstartfn: Option<unsafe extern "C" fn()>,
    /// Have the random numbers of the Go part been initialised?
    pub rand_init: bool,
    pub park: Note,
    pub schedlink: *mut M,
    pub syscalltick: u32,
    /// Stack pointer in `rt_mstart`, to end the thread.
    pub base: usize,
    pub thread: libc::pthread_t,
    pub procid: i32,
    /// fs:0x70 of the thread; null if there is none. `guard_lock` keeps the thread from ending while
    /// another one writes to it.
    pub guard: *mut AtomicUsize,
    pub guard_lock: AtomicBool,
    pub sigmask: libc::sigset_t,
    /// Does the thread handle signals on a stack that was made for it here?
    pub own_altstack: bool,
    /// The thread has ended.
    pub free: AtomicBool,
    pub need_perthread_syscall: AtomicBool,
    /// The context of SetCgoTraceback for the callback that crosscall2 is starting.
    pub cgo_ctxt: usize,
    /// The rate of the timer of CPU profiles of this thread (crates/rt/src/cpuprof.rs), and the timer.
    pub profilehz: i32,
    pub prof_timer: i32,
    pub prof_timer_set: bool,
    /// The M has recorded contention of a lock of the runtime that it released, to be stored when it holds no lock.
    pub lock_prof_pending: bool,
    pub g0_storage: G,
}

/// type timers of time.go
#[repr(C)]
pub struct Timers {
    pub mu: Mutex,
    pub heap: Slice,
    pub len: AtomicU32,
    pub zombies: AtomicI32,
    pub race_ctx: usize,
    pub min_when_heap: AtomicI64,
    pub min_when_modified: AtomicI64,
}

pub const RUNQ: usize = 256;

#[repr(C)]
pub struct P {
    pub id: i32,
    pub status: AtomicU32,
    pub link: *mut P,
    pub m: *mut M,
    pub sudogcache: Slice,
    pub sudogbuf: [*mut u8; 128],
    pub timers: Timers,
    pub pinner_cache: *mut u8,
    /// nextGCMarkWorker. The collector scans the structure up to here.
    pub next_gc_worker: *mut u8,
    /// The P has to run `Schedt::safe_point_fn` at the next safe point.
    pub run_safe_point_fn: AtomicU32,
    /// When it last entered the status Pgcstop.
    pub gc_stop_time: i64,
    pub goroutines_created: u64,
    /// Type wbBuf: the write barrier buffer.
    pub wb_next: usize,
    pub wb_end: usize,
    wb_buf: [usize; 512],
    /// Used by Go code only: mcache, gcw and others.
    go: [usize; GO_P],

    // ---- the rest is for this library only

    pub schedtick: u32,
    pub syscalltick: u32,
    pub sysmontick: Sysmontick,
    /// The M that it had last.
    pub oldm: *mut M,
    pub goidcache: u64,
    pub goidcacheend: u64,
    /// Queue of runnable goroutines. Accessed without lock.
    pub runqhead: AtomicU32,
    pub runqtail: AtomicU32,
    pub runq: [AtomicPtr<G>; RUNQ],
    /// A runnable goroutine that was made ready by the current one and runs next, inheriting its
    /// time slice.
    pub runnext: AtomicPtr<G>,
    /// Goroutines that have ended.
    pub gfree: GList,
}
/// Words for the fields of type p that only Go code uses.
const GO_P: usize = 1400;

#[repr(C)]
pub struct Sysmontick {
    pub schedtick: u32,
    pub syscalltick: u32,
    pub schedwhen: i64,
    pub syscallwhen: i64,
}

/// Linked by `schedlink`.
#[repr(C)]
pub struct GList {
    pub head: *mut G,
    pub size: i32,
}
/// The same with access to the end.
#[repr(C)]
pub struct GQueue {
    pub head: *mut G,
    pub tail: *mut G,
    pub size: i32,
}

/// The state of the scheduler. All fields that are not atomic need `lock`.
#[repr(C)]
pub struct Schedt {
    // The first part is type schedt of overlay/runtime/runtime2_dyigo.go.
    pub lock: Mutex,
    pub gcwaiting: AtomicBool,
    pub npidle: AtomicI32,
    pub nmspinning: AtomicI32,
    pub runq: GQueue,
    /// Integral of GOMAXPROCS over the time up to `procresizetime`.
    pub totaltime: i64,
    pub procresizetime: i64,
    /// Used by Go code only: idleTime and histograms.
    pub go: [usize; GO_SCHED],

    // ---- the rest is for this library only

    pub goidgen: AtomicU64,
    /// Time of the last network poll, 0 if somebody is polling now.
    pub lastpoll: AtomicI64,
    /// Until when that one sleeps.
    pub poll_until: AtomicI64,
    pub polling_net: AtomicI32,
    /// Ms waiting for work.
    pub midle: *mut M,
    pub nmidle: i32,
    /// Locked Ms waiting for work.
    pub nmidlelocked: i32,
    /// Number of Ms that have been created, and the next ID.
    pub mnext: i64,
    pub maxmcount: i32,
    /// System Ms, which do not count for deadlocks.
    pub nmsys: i32,
    pub nmfreed: i64,
    /// System goroutines.
    pub ngsys: AtomicI32,
    pub pidle: AtomicPtr<P>,
    pub needspinning: AtomicU32,
    /// Goroutines of the program do not run, only those of the runtime; `disabled` has those that could.
    pub disable_user: bool,
    pub disabled: GQueue,
    pub goroutines_created: u64,
    /// Goroutines in system calls without a P.
    pub ngsyscall_no_p: AtomicI32,
    pub gfree_lock: Mutex,
    /// Goroutines that have ended, and those of them whose stack has no memory.
    pub gfree: GList,
    pub gfree_clean: GList,
    /// The number of those on the way from one to the other.
    pub gfree_busy: i32,
    /// Ms whose thread has ended or is about to.
    pub freem: *mut M,
    pub stopwait: i32,
    pub stopnote: Note,
    /// For `for_each_p`.
    pub safe_point_fn: *const Code,
    pub safe_point_wait: i32,
    pub safe_point_note: Note,
    pub sysmonwait: AtomicBool,
    pub sysmonnote: Note,
    /// GOMAXPROCS was set by the environment or by a call.
    pub custom_gomaxprocs: bool,
}

/// Words for the fields of type schedt that only Go code uses.
pub const GO_SCHED: usize = 8192;

macro_rules! offsets {
    ($t:ty: $($f:ident),*) => { [$(std::mem::offset_of!($t, $f)),*] };
}
/// Compares offsets of fields with those that Go code has, in the order of rtLayout in
/// overlay/runtime/runtime2_dyigo.go, and the sizes of what it uses of P and Schedt.
#[no_mangle]
pub unsafe extern "C" fn rt_check_layout(got: *const usize, n: usize, p_end: usize, sched_size: usize) {
    let want = [
        &offsets!(G: stackguard0, m, sched, param, atomicstatus, goid, schedlink, waitsince, waitreason, preempt, preempt_stop,
            paniconfault, active_stack_chans, parking_on_chan, coroexit, nocgocallback, fips_indicator, fips_only_bypass, dit_wanted,
            lockedm, writebuf, waiting, labels, timer, sleep_when, select_done, coroarg, bubble, racectx, gcscandone, in_mark_assist,
            syscallsp, gopc, startpc, gc_assist_bytes, scannable, syscallpc)[..],
        &offsets!(M: g0, curg, p, nextp, oldp, id, mallocing, throwing, locks, dying, preemptoff, printlock, traceback, dit_enabled,
            incgo, isextra, spinning, ncgo, locked_ext, locked_int, lockedg, waitunlockf, waitlock, cheaprand, cheaprand64, chacha8,
            preempt_gen, alllink, mstartfn)[..],
        &offsets!(P: id, status, link, m, sudogcache, sudogbuf, timers, pinner_cache, run_safe_point_fn, gc_stop_time, goroutines_created,
            wb_next, go)[..],
        &offsets!(Timers: mu, heap, len, zombies, race_ctx, min_when_heap, min_when_modified)[..],
        &[*WAIT_MUTEX.start() as usize],
        &offsets!(Schedt: lock, gcwaiting, npidle, nmspinning, runq, totaltime, procresizetime, go)[..],
    ]
    .concat();
    let got = std::slice::from_raw_parts(got, n);
    let room = std::mem::offset_of!(P, schedtick) >= p_end && std::mem::offset_of!(Schedt, goidgen) >= sched_size;
    if got != want || !room {
        let text = format!("runtime: structures of crates/rt and overlay/runtime differ: {want:?} {got:?}, end of p: {p_end}, size of schedt: {sched_size}\n");
        crate::write_stderr(text.as_bytes());
        libc::_exit(2);
    }
}
