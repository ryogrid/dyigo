package runtime

import (
	"internal/runtime/atomic"
	"unsafe"
)

// Time and timers. The set of pending timers is kept by crates/rt/src/timer.rs,
// whose struct Timer is the first part of timer. Oracle: time.go.

//go:linkname time_now time.now
func time_now() (sec int64, nsec int32, mono int64) {
	s, n := rt_walltime()
	return s, int32(n), nanotime()
}

//go:linkname time_runtimeNow time.runtimeNow
func time_runtimeNow() (sec int64, nsec int32, mono int64) { return time_now() }

//go:linkname crypto_internal_fips140deps_time_monoTime crypto/internal/fips140deps/time.monoTime
func crypto_internal_fips140deps_time_monoTime() (mono int64) { return nanotime() }

//go:linkname time_runtimeNano time.runtimeNano
func time_runtimeNano() int64 { return nanotime() }

//go:linkname time_runtimeIsBubbled time.runtimeIsBubbled
func time_runtimeIsBubbled() bool { return false }

type timer struct {
	// Fields used by crates/rt, guarded by its lock.
	when      int64
	period    int64
	seq       uintptr        // changes when the timer is stopped or reset
	c         unsafe.Pointer // the channel, or nil for functions
	index     int            // in the heap of pending timers, plus one
	blocked   uint32         // goroutines waiting on the channel
	isSending uint32         // calls of f for the channel that have not ended

	f        func(arg any, seq uintptr, delta int64)
	arg      any
	sendLock mutex // held while sending on the channel
}

// timeTimer is a time.Timer or time.Ticker.
type timeTimer struct {
	c    unsafe.Pointer
	init bool
	timer
}

//go:linkname timeSleep time.Sleep
func timeSleep(ns int64) {
	if ns > 0 {
		rt_sleep(ns)
	}
}

//go:linkname newTimer time.newTimer
func newTimer(when, period int64, f func(arg any, seq uintptr, delta int64), arg any, c unsafe.Pointer) *timeTimer {
	t := new(timeTimer)
	t.f = f
	t.arg = arg
	if c != nil {
		rt_timer_init(&t.timer, c)
	}
	t.reset(when, period)
	t.init = true
	return t
}

//go:linkname stopTimer time.stopTimer
func stopTimer(t *timeTimer) bool { return t.reset(0, 0) }

//go:linkname resetTimer time.resetTimer
func resetTimer(t *timeTimer, when, period int64) bool { return t.reset(when, period) }

// reset sets the time at which the timer fires next, 0 for never, and reports
// whether it was pending. Afterwards no value of the old setting is received.
func (t *timer) reset(when, period int64) bool {
	if when < 0 {
		throw("timer when must be positive")
	}
	if t.c == nil {
		return rt_timer_set(t, when, period)
	}
	lock(&t.sendLock)
	pending := rt_timer_set(t, when, period)
	unlock(&t.sendLock)
	return pending
}

// rtRunTimer calls the function of a timer that has expired delta ns ago.
func rtRunTimer(t *timer, seq uintptr, delta int64) {
	if t.c == nil {
		t.f(t.arg, seq, delta)
		return
	}
	lock(&t.sendLock)
	if t.seq == seq { // otherwise stopped or reset in the meantime
		t.f(t.arg, seq, delta)
	}
	atomic.Xadd(&t.isSending, -1)
	unlock(&t.sendLock)
}

// rtTimers runs timers in a goroutine of its own, started with the first one.
func rtTimers() {
	for {
		var seq uintptr
		var delta int64
		t := rt_timer_next(&seq, &delta)
		rtRunTimer(t, seq, delta)
	}
}
