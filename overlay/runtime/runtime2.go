package runtime

import (
	"internal/abi"
	"internal/chacha8rand"
	"internal/runtime/atomic"
	"internal/runtime/gc"
	"unsafe"
)

// Types of the oracle's runtime2.go, as far as code written in Go needs them.

type mutex struct {
	key uint32
}

func lock(l *mutex)   { rt_mutex_lock(&l.key) }
func unlock(l *mutex) { rt_mutex_unlock(&l.key) }

type funcval struct {
	fn uintptr
	// variable-size, fn-specific data here
}

type iface struct {
	tab  *itab
	data unsafe.Pointer
}

type eface struct {
	_type *_type
	data  unsafe.Pointer
}

func efaceOf(ep *any) *eface {
	return (*eface)(unsafe.Pointer(ep))
}

type itab = abi.ITab

type stack struct {
	lo uintptr
	hi uintptr
}

// g is the part of a goroutine's state that Go code uses. Like its m, it is
// created by the first call of getg; crates/rt has a structure of its own.
type g struct {
	stack          stack
	m              *m
	goid           uint64
	labels         unsafe.Pointer
	writebuf       []byte
	fipsIndicator  uint8
	fipsOnlyBypass bool
	ditWanted      bool
	paniconfault   bool
	preempt        bool
	stackguard0    uintptr
	bubble         *synctestBubble
	schedlink      *g
	wakeups        uint32 // semaphore, see gopark
	nocgocallback  bool
	self           m
}

// m belongs to one goroutine: each has a thread of its own.
type m struct {
	locks       int32
	printlock   int8
	dying       int32
	mallocing   int32
	throwing    throwType
	traceback   uint8
	lockedExt   uint32 // by LockOSThread
	lockedInt   uint32 // by calls from C
	ditEnabled  bool
	cheaprand   uint32
	cheaprand64 uint64
	chacha8     chacha8rand.State
}

type gobuf struct{}

type throwType uint32

const (
	throwTypeNone throwType = iota
	throwTypeUser
	throwTypeRuntime
)

const stackPreempt = 0xfffffffffffffade

const (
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
	maxstacksize uintptr = 1 << 30
	islibrary    bool
	isarchive    bool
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

func getg() *g {
	if gp := (*g)(rt_getg()); gp != nil {
		return gp
	}
	gp := new(g)
	gp.m = &gp.self
	gp.goid = rt_goid()
	gp.stack.lo, gp.stack.hi = rt_stack()
	gp.bubble = rt_bubble()
	rt_setg(unsafe.Pointer(gp))
	mrandinit(gp.m)
	return gp
}

func systemstack(fn func()) { fn() }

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
func breakpoint()      { rt_abort() }
func abort()           { rt_abort() }

func procyieldAsm(cycles uint32) { rt_spin(cycles) }

//go:linkname write
func write(fd uintptr, p unsafe.Pointer, n int32) int32 { return rt_write(fd, p, n) }

func exit(code int32) { rt_exit(code) }

// The hidden first word of write barriers of gc; there are none yet.
var writeBarrier struct {
	enabled bool
}

func bulkBarrierPreWrite(dst, src, size uintptr, typ *abi.Type) {}

func atomicwb(ptr *unsafe.Pointer, new unsafe.Pointer) {}

func cgoCheckMemmove2(typ *_type, dst, src unsafe.Pointer, off, size uintptr) {}
func cgoCheckSliceCopy(typ *_type, dst, src unsafe.Pointer, n int)            {}
func cgoCheckPtrWrite(dst *unsafe.Pointer, src unsafe.Pointer)                {}

func addb(p *byte, n uintptr) *byte {
	return (*byte)(unsafe.Pointer(uintptr(unsafe.Pointer(p)) + n))
}

type notInHeap struct{}

func bulkBarrierPreWriteSrcOnly(dst, src, size uintptr, typ *abi.Type) {}

// zerobase is the base address for 0-byte allocations made in Go code.
var zerobase uintptr

// freegc may reuse memory before the next collection. It is only a hint.
func freegc(ptr unsafe.Pointer, size uintptr, noscan bool) {}

func checkptrStraddles(ptr unsafe.Pointer, size uintptr) bool { return false }

func enableWER() {}
