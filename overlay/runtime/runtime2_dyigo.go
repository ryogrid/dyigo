package runtime

import (
	"internal/chacha8rand"
	"internal/runtime/atomic"
	"internal/goarch"
	"unsafe"
)

// The parts of the oracle's runtime2.go that differ. The scheduler is in crates/rt.

// gobuf is where a goroutine continues.
type gobuf struct {
	sp uintptr // struct Saved of crates/rt
}

// g is the first part of struct G in crates/rt/src/runtime2.rs. The fields have the meaning that they
// have in the oracle.
type g struct {
	stack            stack
	stackguard0      uintptr
	m                *m
	sched            gobuf
	param            unsafe.Pointer
	atomicstatus     atomic.Uint32
	goid             uint64
	schedlink        guintptr
	waitsince        int64
	waitreason       waitReason
	preempt          bool
	preemptStop      bool
	paniconfault     bool
	activeStackChans bool
	parkingOnChan    atomic.Bool
	coroexit         bool
	nocgocallback    bool
	fipsIndicator    uint8
	fipsOnlyBypass   bool
	ditWanted        bool
	lockedm          muintptr
	writebuf         []byte
	waiting          *sudog
	labels           unsafe.Pointer
	timer            *timer
	sleepWhen        int64
	selectDone       atomic.Uint32
	coroarg          *coro
	bubble           *synctestBubble
	racectx          uintptr

	// For the collector.

	gcscandone      bool // protected by _Gscan bit in status
	inMarkAssist    bool
	preemptShrink   bool
	asyncSafePoint  bool
	runningCleanups atomic.Bool
	sig             uint32
	secret          int32
	syscallsp       uintptr // above it the stack does not change; 0 if not in a system call
	gopc            uintptr // pc of go statement that created this goroutine
	startpc         uintptr // pc of goroutine function
	gcAssistBytes   int64
	valgrindStackID uintptr
	// scannable is what the goroutine has added to the size of stacks, see addScannable.
	scannable uintptr

	goroutineProfiled goroutineProfileStateHolder
	ancestors         *[]ancestorInfo // always nil

	end struct{}
}

// m is the first part of struct M in crates/rt/src/runtime2.rs.
type m struct {
	g0          *g
	curg        *g
	p           puintptr
	nextp       puintptr
	oldp        puintptr
	id          int64
	mallocing   int32
	throwing    throwType
	locks       int32
	dying       int32
	preemptoff  string
	printlock   int8
	traceback   uint8
	ditEnabled  bool
	incgo       bool
	isextra     bool
	spinning    bool
	ncgo        int32
	lockedExt   uint32
	lockedInt   uint32
	lockedg     guintptr
	waitunlockf func(*g, unsafe.Pointer) bool
	waitlock    unsafe.Pointer
	cheaprand   uint32
	cheaprand64 uint64
	chacha8     chacha8rand.State

	gsignal      *g // always nil: signal handlers run no Go code
	preemptGen   atomic.Uint32
	alllink      *m // on allm
	mLockProfile mLockProfile
	profStack    []uintptr   // used for memory/block/mutex stack traces
	createstack  [32]uintptr // not filled in

	end struct{}
}

// p is the first part of struct P in crates/rt/src/runtime2.rs.
type p struct {
	id         int32
	status     uint32
	link       puintptr
	m          muintptr
	sudogcache []*sudog
	sudogbuf   [128]*sudog
	timers     timers

	pinnerCache      *pinner
	nextGCMarkWorker *gcBgMarkWorkerNode

	// The collector scans all that is above as a root. The rest has no pointers to the heap, or
	// only those that it accounts for itself.

	runSafePointFn uint32 // if 1, run sched.safePointFn at next safe point
	gcStopTime     int64  // nanotime when this P last entered _Pgcstop
	goroutinesCreated uint64
	wbBuf             wbBuf

	mcache     *mcache
	pcache     pageCache
	mspancache struct {
		len int
		buf [128]*mspan
	}
	palloc persistentAlloc // per-P to avoid mutex

	// Per-P GC state
	gcAssistTime          int64        // Nanoseconds in assistAlloc
	gcFractionalMarkTime  atomic.Int64 // Nanoseconds in fractional mark worker
	limiterEvent          limiterEvent
	gcMarkWorkerMode      gcMarkWorkerMode
	gcMarkWorkerStartTime int64
	gcw                   gcWork
	statsSeq              atomic.Uint32
	trace                 struct{ reclaimed uintptr }

	cleanups       *cleanupBlock
	cleanupsQueued uint64 // monotonic count of cleanups queued by this P

	maxStackScanDelta int64
	scannedStackSize  uint64 // stack size of goroutines scanned by this P
	scannedStacks     uint64 // number of goroutines scanned by this P

	end struct{}
}

// rtLayout has crates/rt check that it agrees on the layout of these structures.
func rtLayout() {
	var g g
	var m m
	var p p
	var t timers
	offsets := []uintptr{
		unsafe.Offsetof(g.stackguard0), unsafe.Offsetof(g.m), unsafe.Offsetof(g.sched), unsafe.Offsetof(g.param),
		unsafe.Offsetof(g.atomicstatus), unsafe.Offsetof(g.goid), unsafe.Offsetof(g.schedlink), unsafe.Offsetof(g.waitsince),
		unsafe.Offsetof(g.waitreason), unsafe.Offsetof(g.preempt), unsafe.Offsetof(g.preemptStop), unsafe.Offsetof(g.paniconfault),
		unsafe.Offsetof(g.activeStackChans), unsafe.Offsetof(g.parkingOnChan), unsafe.Offsetof(g.coroexit),
		unsafe.Offsetof(g.nocgocallback), unsafe.Offsetof(g.fipsIndicator), unsafe.Offsetof(g.fipsOnlyBypass),
		unsafe.Offsetof(g.ditWanted), unsafe.Offsetof(g.lockedm), unsafe.Offsetof(g.writebuf), unsafe.Offsetof(g.waiting),
		unsafe.Offsetof(g.labels), unsafe.Offsetof(g.timer), unsafe.Offsetof(g.sleepWhen), unsafe.Offsetof(g.selectDone),
		unsafe.Offsetof(g.coroarg), unsafe.Offsetof(g.bubble), unsafe.Offsetof(g.racectx), unsafe.Offsetof(g.gcscandone),
		unsafe.Offsetof(g.inMarkAssist), unsafe.Offsetof(g.syscallsp), unsafe.Offsetof(g.gopc), unsafe.Offsetof(g.startpc),
		unsafe.Offsetof(g.gcAssistBytes), unsafe.Offsetof(g.scannable), unsafe.Offsetof(g.end),

		unsafe.Offsetof(m.g0), unsafe.Offsetof(m.curg), unsafe.Offsetof(m.p), unsafe.Offsetof(m.nextp), unsafe.Offsetof(m.oldp),
		unsafe.Offsetof(m.id), unsafe.Offsetof(m.mallocing), unsafe.Offsetof(m.throwing), unsafe.Offsetof(m.locks),
		unsafe.Offsetof(m.dying), unsafe.Offsetof(m.preemptoff), unsafe.Offsetof(m.printlock), unsafe.Offsetof(m.traceback),
		unsafe.Offsetof(m.ditEnabled), unsafe.Offsetof(m.incgo), unsafe.Offsetof(m.isextra), unsafe.Offsetof(m.spinning),
		unsafe.Offsetof(m.ncgo), unsafe.Offsetof(m.lockedExt), unsafe.Offsetof(m.lockedInt), unsafe.Offsetof(m.lockedg),
		unsafe.Offsetof(m.waitunlockf), unsafe.Offsetof(m.waitlock), unsafe.Offsetof(m.cheaprand), unsafe.Offsetof(m.cheaprand64),
		unsafe.Offsetof(m.chacha8), unsafe.Offsetof(m.preemptGen), unsafe.Offsetof(m.alllink), unsafe.Offsetof(m.end),

		unsafe.Offsetof(p.id), unsafe.Offsetof(p.status), unsafe.Offsetof(p.link), unsafe.Offsetof(p.m),
		unsafe.Offsetof(p.sudogcache), unsafe.Offsetof(p.sudogbuf), unsafe.Offsetof(p.timers), unsafe.Offsetof(p.pinnerCache),
		unsafe.Offsetof(p.runSafePointFn), unsafe.Offsetof(p.gcStopTime), unsafe.Offsetof(p.goroutinesCreated),
		unsafe.Offsetof(p.wbBuf), unsafe.Offsetof(p.mcache),

		unsafe.Offsetof(t.mu), unsafe.Offsetof(t.heap), unsafe.Offsetof(t.len), unsafe.Offsetof(t.zombies),
		unsafe.Offsetof(t.raceCtx), unsafe.Offsetof(t.minWhenHeap), unsafe.Offsetof(t.minWhenModified),

		uintptr(waitReasonSyncMutexLock),

		unsafe.Offsetof(sched.lock), unsafe.Offsetof(sched.gcwaiting), unsafe.Offsetof(sched.npidle), unsafe.Offsetof(sched.nmspinning),
		unsafe.Offsetof(sched.runq), unsafe.Offsetof(sched.totaltime), unsafe.Offsetof(sched.procresizetime), unsafe.Offsetof(sched.idleTime),
	}
	rt_check_layout(unsafe.SliceData(offsets), len(offsets), unsafe.Offsetof(p.end), unsafe.Sizeof(sched))
}

// schedt is the first part of struct Schedt in crates/rt/src/runtime2.rs, followed by what only Go
// code uses.
type schedt struct {
	lock       mutex
	gcwaiting  atomic.Bool // gc is waiting to run
	npidle     atomic.Int32
	nmspinning atomic.Int32
	runq       gQueue // global runnable queue

	// totaltime = ∫gomaxprocs dt up to procresizetime
	totaltime      int64
	procresizetime int64 // nanotime() of last change to gomaxprocs

	// idleTime is the total CPU time Ps have "spent" idle, reset on each GC cycle.
	idleTime atomic.Int64

	sysmonlock mutex // for tests that stop sysmon; it does not change statistics here

	// For metrics; see there.
	timeToRun            timeHistogram
	stwStoppingTimeGC    timeHistogram
	stwStoppingTimeOther timeHistogram
	stwTotalTimeGC       timeHistogram
	stwTotalTimeOther    timeHistogram
}

// Central caches of sudog structs, which the oracle has in sched. A root, which sched is not.
var sudogs struct {
	lock  mutex
	cache *sudog
}

// Variables of crates/rt.

//go:cgo_import_static rt_sched
//go:linkname sched rt_sched
var sched schedt

//go:cgo_import_static rt_gomaxprocs_now
//go:linkname gomaxprocs rt_gomaxprocs_now
var gomaxprocs int32

//go:cgo_import_static rt_allp
//go:linkname allp rt_allp
var allp []*p // len(allp) == gomaxprocs

//go:cgo_import_static rt_allgs
//go:linkname allgs rt_allgs
var allgs []*g

//go:cgo_import_static rt_gcsema
//go:linkname gcsema rt_gcsema
var gcsema uint32 // initially 1

//go:cgo_import_static rt_worldsema
//go:linkname worldsema rt_worldsema
var worldsema uint32 // initially 1

//go:cgo_import_static rt_write_barrier
//go:linkname writeBarrier rt_write_barrier
var writeBarrier struct {
	enabled bool    // compiler emits a check of this before calling write barrier
	pad     [3]byte // compiler uses 32-bit load for "enabled" field
	alignme uint64  // guarantee alignment so that compiler can use a 32 or 64-bit load
}

//go:cgo_import_static rt_gc_blacken_enabled
//go:linkname gcBlackenEnabled rt_gc_blacken_enabled
var gcBlackenEnabled uint32

// Not used here.
type mPadded struct{}

// forcegcperiod is the maximum time in nanoseconds between garbage
// collections. crates/rt/src/proc.rs has the same constant.
var forcegcperiod int64 = 2 * 60 * 1e9

type throwType uint32

const (
	throwTypeNone throwType = iota
	throwTypeUser
	throwTypeRuntime
)

func getcallerfp() uintptr { return 0 }

const (
	stackPreempt = 0xfffffffffffffade

	fixedStack       = 2048
	stackMin         = 2048
	stackGuard       = 928
	_NumStackOrders  = 4
	uintptrMask      = 1<<(8*goarch.PtrSize) - 1
	preemptMSupported = true

	defaultTraceAdvancePeriod = 1e9
	aixStaticDataBase         = 0
	osHasLowResClockInt       = 0
)

var (
	panicking    atomic.Uint32
	// runningPanicDefers is non-zero while crates/rt runs deferred functions for a panic. It is used
	// to try hard to get a panic stack trace out when exiting.
	runningPanicDefers atomic.Uint32
	maxstacksize uintptr = 1000000000
	godebugEnvOK bool
)

func round2(x int32) int32 {
	s := uint(0)
	for 1<<s < x {
		s++
	}
	return 1 << s
}

func nanotime() int64  { return rt_nanotime() }
func cputicks() int64  { return rt_nanotime() }
func osyield()         { rt_yield() }
func usleep(us uint32) { rt_usleep(us) }
func breakpoint()      { rt_breakpoint() }

// abort crashes the runtime in situations where even throw might not work.
//
//go:noinline
func abort() {
	for {
		rt_breakpoint()
	}
}

func procyieldAsm(cycles uint32) { rt_spin(cycles) }

//go:linkname write
func write(fd uintptr, p unsafe.Pointer, n int32) int32 { return rt_write(fd, p, n) }

func exit(code int32) { rt_exit(code) }

func cgoCheckMemmove2(typ *_type, dst, src unsafe.Pointer, off, size uintptr) {}
func cgoCheckSliceCopy(typ *_type, dst, src unsafe.Pointer, n int)            {}
func cgoCheckPtrWrite(dst *unsafe.Pointer, src unsafe.Pointer)                {}

func checkptrStraddles(ptr unsafe.Pointer, size uintptr) bool { return false }

func enableWER() {}
