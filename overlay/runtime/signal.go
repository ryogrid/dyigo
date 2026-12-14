package runtime

import "internal/runtime/atomic"

// Signals for os and os/signal; crates/rt/src/signal.rs has the handlers.
// Oracle: sigqueue.go, signal_unix.go.

const (
	_NSIG    = 65
	_SIGBUS  = 7
	_SIGPIPE = 13
	_SIGSEGV = 11
)

var sigIgnored = [3]uint32{uint32(rt_signals_ignored())}

//go:linkname rt_signals_ignored rt_signals_ignored
func rt_signals_ignored() uint64

// Actions for rt_signal_set.
const (
	sigActionDefault = iota
	sigActionIgnore
	sigActionNotify
)

//go:linkname signal_recv os/signal.signal_recv
func signal_recv() uint32 {
	for {
		seen := rt_signal_arrivals()
		if s := rt_signal_poll(); s != 0 {
			return s
		}
		entersyscallblock()
		rt_signal_wait(seen)
		exitsyscall()
	}
}

//go:linkname signalWaitUntilIdle os/signal.signalWaitUntilIdle
func signalWaitUntilIdle() {
	for !rt_signal_idle() {
		Gosched()
	}
}

func setSignal(s uint32, action int) {
	if s >= _NSIG {
		return
	}
	if action == sigActionIgnore {
		atomic.Or(&sigIgnored[s/32], 1<<(s&31))
	} else {
		atomic.And(&sigIgnored[s/32], ^uint32(1<<(s&31)))
	}
	rt_signal_set(s, action)
}

//go:linkname signal_enable os/signal.signal_enable
func signal_enable(s uint32) { setSignal(s, sigActionNotify) }

//go:linkname signal_disable os/signal.signal_disable
func signal_disable(s uint32) { setSignal(s, sigActionDefault) }

//go:linkname signal_ignore os/signal.signal_ignore
func signal_ignore(s uint32) { setSignal(s, sigActionIgnore) }

//go:linkname signal_ignored os/signal.signal_ignored
func signal_ignored(s uint32) bool {
	return s < _NSIG && atomic.Load(&sigIgnored[s/32])&(1<<(s&31)) != 0
}

//go:linkname os_sigpipe os.sigpipe
func os_sigpipe() { rt_sigpipe() }

//go:linkname ignoreSIGSYS os.ignoreSIGSYS
func ignoreSIGSYS() { rt_signal_set(31, sigActionIgnore) }

//go:linkname restoreSIGSYS os.restoreSIGSYS
func restoreSIGSYS() { rt_signal_set(31, sigActionDefault) }
