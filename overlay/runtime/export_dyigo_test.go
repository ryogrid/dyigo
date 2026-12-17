package runtime

import (
	"internal/runtime/atomic"
	"unsafe"
)

// What the tests listed in overlay/MANIFEST need of the oracle's export_test.go.




func Netpoll(delta int64) { rt_netpoll_test(delta) }

// rt_netpoll_test drops the goroutines that become ready.
//
//go:linkname rt_netpoll_test rt_netpoll_test
func rt_netpoll_test(delay int64)

//go:linkname Entersyscall runtime.entersyscall
func Entersyscall()

// Replacements for declarations of export_test.go that are about things which are different or not there. The tests
// that use them are not in the list.

const PreemptMSupported = false // goroutines are preempted at function calls and in loops

const CrashStackImplemented = true

func G0StackOverflow() {
	systemstack(func() { stackOverflow(0) })
}

func stackOverflow(n int) int {
	var a [256]byte
	a[n%256] = 1
	return stackOverflow(n+1) + int(a[(n*7)%256])
}

// The queues of the scheduler are tested in crates/rt/src/proc.rs.

func RunSchedLocalQueueTest()               {}
func RunSchedLocalQueueStealTest()          {}
func RunSchedLocalQueueEmptyTest(iters int) {}

const (
	TracebackInnerFrames = 50
	TracebackOuterFrames = 50
	ProfBufBlocking      = 0
	ProfBufNonBlocking   = 1
)

var (
	Fadd64, Fsub64, Fmul64, Fdiv64, F64to32, F32to64, Fcmp64, Fintto64, F64toint struct{}

	X86HasAVX = new(bool)
)

type (
	ProfBuf         struct{}
	RWMutex         struct{}
	XRegPerG        struct{}
	TraceMap        struct{}
	TraceStackTable struct{}
)

func NewProfBuf(hdrsize, bufwords, tags int) *ProfBuf                                { return nil }
func (p *ProfBuf) Write(tag *unsafe.Pointer, now int64, hdr []uint64, stk []uintptr) {}
func (p *ProfBuf) Read(mode int) ([]uint64, []unsafe.Pointer, bool)                  { return nil, nil, false }
func (p *ProfBuf) Close()                                                            {}

func (rw *RWMutex) Init()    {}
func (rw *RWMutex) RLock()   {}
func (rw *RWMutex) RUnlock() {}
func (rw *RWMutex) Lock()    {}
func (rw *RWMutex) Unlock()  {}

func (m *TraceMap) PutString(s string) (uint64, bool) { return 0, false }
func (m *TraceMap) Reset()                            {}
func (t *TraceStackTable) Reset()                     {}
func TraceStack(gp *G, tab *TraceStackTable)          {}

// Stacks do not move.

func ShrinkStackAndVerifyFramePointers() {}

type StackPoisonCopyRestore int

func (s StackPoisonCopyRestore) Restore()     {}
func StackPoisonCopy() StackPoisonCopyRestore { return 0 }

var deadlock mutex

func TracebackSystemstack(stk []uintptr, i int) int { return 0 }
func FPCallers(pcBuf []uintptr) int                 { return callers(0, pcBuf) }
func UnsafePoint(pc uintptr) bool                   { return false }

// MutexContended reports whether somebody has slept waiting for l (SLEEPING in crates/rt/src/lock.rs).
func MutexContended(l *mutex) bool { return atomic.Loaduintptr(&l.key) == 2 }

func FuncNamePiecesForPrint(name string) (string, string, string, string, string) {
	return name, "", "", "", ""
}
