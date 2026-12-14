package runtime

import (
	"internal/chacha8rand"
	"internal/runtime/atomic"
	"internal/runtime/gc"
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
	end              struct{}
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
	end         struct{}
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
	end        struct{}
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
		unsafe.Offsetof(g.coroarg), unsafe.Offsetof(g.bubble), unsafe.Offsetof(g.racectx), unsafe.Offsetof(g.end),

		unsafe.Offsetof(m.g0), unsafe.Offsetof(m.curg), unsafe.Offsetof(m.p), unsafe.Offsetof(m.nextp), unsafe.Offsetof(m.oldp),
		unsafe.Offsetof(m.id), unsafe.Offsetof(m.mallocing), unsafe.Offsetof(m.throwing), unsafe.Offsetof(m.locks),
		unsafe.Offsetof(m.dying), unsafe.Offsetof(m.preemptoff), unsafe.Offsetof(m.printlock), unsafe.Offsetof(m.traceback),
		unsafe.Offsetof(m.ditEnabled), unsafe.Offsetof(m.incgo), unsafe.Offsetof(m.isextra), unsafe.Offsetof(m.spinning),
		unsafe.Offsetof(m.ncgo), unsafe.Offsetof(m.lockedExt), unsafe.Offsetof(m.lockedInt), unsafe.Offsetof(m.lockedg),
		unsafe.Offsetof(m.waitunlockf), unsafe.Offsetof(m.waitlock), unsafe.Offsetof(m.cheaprand), unsafe.Offsetof(m.cheaprand64),
		unsafe.Offsetof(m.chacha8), unsafe.Offsetof(m.end),

		unsafe.Offsetof(p.id), unsafe.Offsetof(p.status), unsafe.Offsetof(p.link), unsafe.Offsetof(p.m),
		unsafe.Offsetof(p.sudogcache), unsafe.Offsetof(p.sudogbuf), unsafe.Offsetof(p.timers), unsafe.Offsetof(p.end),

		unsafe.Offsetof(t.mu), unsafe.Offsetof(t.heap), unsafe.Offsetof(t.len), unsafe.Offsetof(t.zombies),
		unsafe.Offsetof(t.raceCtx), unsafe.Offsetof(t.minWhenHeap), unsafe.Offsetof(t.minWhenModified),
	}
	rt_check_layout(unsafe.SliceData(offsets), len(offsets))
}

// sched has what is left of the scheduler's state in Go.
var sched struct {
	// Central cache of sudog structs.
	sudoglock  mutex
	sudogcache *sudog
}

// Not used here.
type lfstack uint64
type schedt struct{}
type mPadded struct{}
type pMask []uint32

type throwType uint32

const (
	throwTypeNone throwType = iota
	throwTypeUser
	throwTypeRuntime
)

func getcallerfp() uintptr { return 0 }

const (
	stackPreempt = 0xfffffffffffffade

	_PageSize         = 1 << gc.PageShift
	pageSize          = _PageSize
	maxSmallSize      = gc.MaxSmallSize
	maxAlloc          = 1 << 48
	maxProfStackDepth = 1024
	physPageSize      = 4096
	fixedStack        = 2048
	maxTinySize       = 16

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

type sysMemStat uint64

var memstats struct {
	other_sys sysMemStat
}

type moduledata struct {
	data uintptr
}

var firstmoduledata moduledata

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

// The hidden first word of write barriers of gc; there are none yet.
var writeBarrier struct {
	enabled bool
}

func bulkBarrierPreWrite(dst, src, size uintptr, typ *_type) {}

func atomicwb(ptr *unsafe.Pointer, new unsafe.Pointer) {}

func typeBitsBulkBarrier(typ *_type, dst, src, size uintptr) {}

func cgoCheckMemmove2(typ *_type, dst, src unsafe.Pointer, off, size uintptr) {}
func cgoCheckSliceCopy(typ *_type, dst, src unsafe.Pointer, n int)            {}
func cgoCheckPtrWrite(dst *unsafe.Pointer, src unsafe.Pointer)                {}

func addb(p *byte, n uintptr) *byte {
	return (*byte)(unsafe.Pointer(uintptr(unsafe.Pointer(p)) + n))
}

type notInHeap struct{}

func bulkBarrierPreWriteSrcOnly(dst, src, size uintptr, typ *_type) {}

// zerobase is the base address for 0-byte allocations made in Go code.
var zerobase uintptr

// freegc may reuse memory before the next collection. It is only a hint.
func freegc(ptr unsafe.Pointer, size uintptr, noscan bool) {}

func checkptrStraddles(ptr unsafe.Pointer, size uintptr) bool { return false }

func enableWER() {}
