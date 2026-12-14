package runtime

import "unsafe"

// What the tests listed in overlay/MANIFEST need of the oracle's export_test.go.

var Nanotime = nanotime
var NetpollBreak = netpollBreak
var NetpollGenericInit = netpollGenericInit
var Usleep = usleep
var Semacquire = semacquire
var Semrelease1 = semrelease1

const PreemptMSupported = false // goroutines are preempted at function calls and in loops
const CrashStackImplemented = true

type TimeTimer = timeTimer

func Netpoll(delta int64) { rt_netpoll_test(delta) }

// rt_netpoll_test drops the goroutines that become ready.
//
//go:linkname rt_netpoll_test rt_netpoll_test
func rt_netpoll_test(delay int64)

func LockOSCounts() (external, internal uint32) {
	gp := getg()
	if gp.m.lockedExt+gp.m.lockedInt == 0 {
		if gp.lockedm != 0 {
			panic("lockedm on non-locked goroutine")
		}
	} else {
		if gp.lockedm == 0 {
			panic("nil lockedm on locked goroutine")
		}
	}
	return gp.m.lockedExt, gp.m.lockedInt
}

func RunGetgThreadSwitchTest() {
	// Test that getg works correctly with thread switch.
	ch := make(chan int)
	go func(ch chan int) {
		ch <- 5
		LockOSThread()
	}(ch)

	g1 := getg()

	// Block on a receive. This is likely to get us a thread
	// switch. If we yield to the sender goroutine, it will
	// lock the thread, forcing us to resume on a different
	// thread.
	<-ch

	g2 := getg()
	if g1 != g2 {
		panic("g1 != g2")
	}

	// Also test getg after some control flow, as the
	// backend is sensitive to control flow.
	g3 := getg()
	if g1 != g3 {
		panic("g1 != g3")
	}
}

func SemNwait(addr *uint32) uint32 {
	root := semtable.rootFor(addr)
	return root.nwait.Load()
}

const SemTableSize = semTabSize

// SemTable is a wrapper around semTable exported for testing.
type SemTable struct {
	semTable
}

// Enqueue simulates enqueuing a waiter for a semaphore (or lock) at addr.
func (t *SemTable) Enqueue(addr *uint32) {
	s := acquireSudog()
	s.releasetime = 0
	s.acquiretime = 0
	s.ticket = 0
	t.semTable.rootFor(addr).queue(addr, s, false)
}

// Dequeue simulates dequeuing a waiter for a semaphore (or lock) at addr.
//
// Returns true if there actually was a waiter to be dequeued.
func (t *SemTable) Dequeue(addr *uint32) bool {
	s, _, _ := t.semTable.rootFor(addr).dequeue(addr)
	if s != nil {
		releaseSudog(s)
		return true
	}
	return false
}

func PanicForTesting(b []byte, i int) byte { return b[i] }

func G0StackOverflow() {
	systemstack(func() { stackOverflow(0) })
}

func stackOverflow(n int) int {
	var a [256]byte
	a[n%256] = 1
	return stackOverflow(n+1) + int(a[(n*7)%256])
}

var _ unsafe.Pointer

var alwaysFalse bool

//go:linkname Entersyscall runtime.entersyscall
func Entersyscall()

func Exitsyscall() { exitsyscall() }

var escapeSink any

// Escape forces any pointers in x to escape to the heap.
func Escape[T any](x T) T {
	if alwaysFalse {
		escapeSink = x
	}
	return x
}

const (
	BubbleAssocUnbubbled     = bubbleAssocUnbubbled
	BubbleAssocCurrentBubble = bubbleAssocCurrentBubble
	BubbleAssocOtherBubble   = bubbleAssocOtherBubble
)
