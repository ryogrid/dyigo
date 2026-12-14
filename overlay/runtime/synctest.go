package runtime

import (
	"internal/runtime/atomic"
	"unsafe"
)

// Bubbles of package testing/synctest; crates/rt/src/bubble.rs does the accounting.
// Oracle: synctest.go.

// A synctestBubble is a set of goroutines started by synctest.Run.
type synctestBubble struct {
	// Fields used by crates/rt, guarded by its lock.
	now                    int64 // current fake time
	timers                 unsafe.Pointer
	ntimers                int
	root, waiter, main     unsafe.Pointer
	next                   unsafe.Pointer
	total, running, active int
	waiting, done          bool

	id uint64 // unique id
}

//go:linkname rt_bubble rt_bubble
func rt_bubble() *synctestBubble

//go:linkname rt_bubble_set rt_bubble_set
func rt_bubble_set(b *synctestBubble)

//go:linkname rt_bubble_run rt_bubble_run
func rt_bubble_run(b *synctestBubble, main unsafe.Pointer)

//go:linkname rt_bubble_idle rt_bubble_idle
func rt_bubble_idle(b *synctestBubble) bool

//go:linkname rt_bubble_end rt_bubble_end
func rt_bubble_end(b *synctestBubble) uint64

//go:linkname rt_bubble_wait rt_bubble_wait
func rt_bubble_wait(b *synctestBubble) bool

//go:linkname rt_bubble_active rt_bubble_active
func rt_bubble_active(b *synctestBubble, n int)

//go:linkname rt_bubble_timer rt_bubble_timer
func rt_bubble_timer(b *synctestBubble, seq *uintptr, delta *int64) *timer

var bubbleGen atomic.Uint64 // bubble ID counter

//go:linkname synctestRun internal/synctest.Run
func synctestRun(f func()) {
	gp := getg()
	if gp.bubble != nil {
		panic("synctest.Run called from within a synctest bubble")
	}
	const synctestBaseTime = 946684800000000000 // midnight UTC 2000-01-01
	bubble := &synctestBubble{id: bubbleGen.Add(1), now: synctestBaseTime}
	gp.bubble = bubble
	rt_bubble_run(bubble, *(*unsafe.Pointer)(unsafe.Pointer(&f)))
	for {
		var seq uintptr
		var delta int64
		for t := rt_bubble_timer(bubble, &seq, &delta); t != nil; t = rt_bubble_timer(bubble, &seq, &delta) {
			rtRunTimer(t, seq, delta)
		}
		if !rt_bubble_idle(bubble) {
			break
		}
	}
	left := rt_bubble_end(bubble)
	gp.bubble = nil
	const done = 1 << 63
	if left&^done != 0 {
		var reason string
		if left&done != 0 {
			reason = "deadlock: main bubble goroutine has exited but blocked goroutines remain"
		} else {
			reason = "deadlock: all goroutines in bubble are blocked"
		}
		panic(synctestDeadlockError{reason: reason, bubble: bubble})
	}
}

type synctestDeadlockError struct {
	reason string
	bubble *synctestBubble
}

var _ error = synctestDeadlockError{}

func (e synctestDeadlockError) Error() string {
	return e.reason
}

//go:linkname synctestWait internal/synctest.Wait
func synctestWait() {
	gp := getg()
	if gp.bubble == nil {
		panic("goroutine is not in a bubble")
	}
	if !rt_bubble_wait(gp.bubble) {
		panic("wait already in progress")
	}
}

//go:linkname synctest_isInBubble internal/synctest.IsInBubble
func synctest_isInBubble() bool {
	return getg().bubble != nil
}

//go:linkname synctest_acquire internal/synctest.acquire
func synctest_acquire() any {
	if bubble := getg().bubble; bubble != nil {
		rt_bubble_active(bubble, 1)
		return bubble
	}
	return nil
}

//go:linkname synctest_release internal/synctest.release
func synctest_release(bubble any) {
	rt_bubble_active(bubble.(*synctestBubble), -1)
}

//go:linkname synctest_inBubble internal/synctest.inBubble
func synctest_inBubble(bubble any, f func()) {
	gp := getg()
	if gp.bubble != nil {
		panic("goroutine is already bubbled")
	}
	gp.bubble = bubble.(*synctestBubble)
	rt_bubble_set(gp.bubble)
	defer func() {
		gp.bubble = nil
		rt_bubble_set(nil)
	}()
	f()
}

const (
	bubbleAssocUnbubbled     = iota // not associated with any bubble
	bubbleAssocCurrentBubble        // associated with the current bubble
	bubbleAssocOtherBubble          // associated with a different bubble
)

// specialBubble is a kind of entry in the table of mfinal.go; its payload is the bubble.
const specialBubble = 3

//go:linkname synctest_associate internal/synctest.associate
func synctest_associate(p unsafe.Pointer) int {
	if base, _ := rt_object(p); base == 0 {
		return bubbleAssocUnbubbled
	}
	bubble := getg().bubble
	if rt_special_add(p, specialBubble, unsafe.Pointer(bubble)) || rt_special_get(p, specialBubble) == unsafe.Pointer(bubble) {
		return bubbleAssocCurrentBubble
	}
	return bubbleAssocOtherBubble
}

//go:linkname synctest_disassociate internal/synctest.disassociate
func synctest_disassociate(p unsafe.Pointer) {
	rt_special_remove(p, specialBubble, nil)
}

//go:linkname synctest_isAssociated internal/synctest.isAssociated
func synctest_isAssociated(p unsafe.Pointer) bool {
	return rt_special_get(p, specialBubble) == unsafe.Pointer(getg().bubble)
}
