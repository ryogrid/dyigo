package runtime

import (
	"internal/abi"
	"internal/runtime/atomic"
	"unsafe"
)

// Calls between Go and C. The switch to the stack of the thread and the rest of the work are in
// crates/rt/src/cgo.rs.

var ncgocall atomic.Int64

// extraMInUse is the number of threads created by C that are bound to an M; kept by crates/rt.
var extraMInUse atomic.Uint32

// cgocall calls the C function fn, and returns what it returns.
//
//go:linkname cgocall
func cgocall(fn, arg unsafe.Pointer) int32 {
	if !iscgo {
		throw("cgocall unavailable")
	}
	if fn == nil {
		throw("cgocall nil")
	}
	ncgocall.Add(1)
	return rt_cgocall(fn, arg)
}

// NumCgoCall returns the number of cgo calls made by the current process.
func NumCgoCall() int64 { return ncgocall.Load() }

var (
	mainInitDone     atomic.Bool
	mainInitDoneChan chan bool
)

// rtInitDone is called by the program between the initialisation of all packages and
// main.main.
func rtInitDone() {
	initDone = true
	unlockOSThread()
	if iscgo {
		mainInitDone.Store(true)
		close(mainInitDoneChan)
	}
}

// cgocallbackg is called by callbackg in crates/rt, for calls from C back to Go. foreign is
// set on a thread that was not created here: then fn may have to wait until all packages are
// initialised.
func cgocallbackg(fn, frame unsafe.Pointer, foreign bool) {
	if getg().nocgocallback {
		panic("runtime: function marked with #cgo nocallback called back into Go")
	}
	if foreign && !mainInitDone.Load() {
		<-mainInitDoneChan
	}
	var cb func(frame unsafe.Pointer)
	cbFV := funcval{uintptr(fn)}
	*(*unsafe.Pointer)(unsafe.Pointer(&cb)) = unsafe.Pointer(&cbFV)
	cb(frame)
}

// Parts of the oracle's cgocall.go for its system stacks.

func callbackUpdateSystemStack() {}
func cgocallbackg1()             {}
func unwindm()                   {}

// Update the C environment if cgo is loaded.
func setenv_c(k string, v string) {
	if iscgo {
		rt_setenv(cstring(k), cstring(v))
	}
}

func unsetenv_c(k string) {
	if iscgo {
		rt_setenv(cstring(k), nil)
	}
}

// cgoIsGoPointer reports whether the pointer points to the heap or to a Go variable that
// can contain pointers.
func cgoIsGoPointer(p unsafe.Pointer) bool {
	return p != nil && (inheap(uintptr(p)) || rt_is_global(p))
}

