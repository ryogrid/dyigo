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

func inheap(p uintptr) bool {
	base, _ := rt_object(unsafe.Pointer(p))
	return base != 0
}

// cgoCheckUnknownPointer is called for an arbitrary pointer into Go
// memory. It checks whether that Go memory contains any other
// pointer into unpinned Go memory. If it does, we panic. The heap does not know the types
// of objects, so every word with the value of such a pointer counts.
func cgoCheckUnknownPointer(p unsafe.Pointer, msg cgoErrorMsg) (base, i uintptr) {
	base, size := rt_object(p)
	if base == 0 {
		if rt_is_global(p) {
			// We have no way to know the size of the object.
			// We have to assume that it might contain a pointer.
			panic(cgoFormatErr(msg, abi.Pointer))
		}
		return
	}
	if rt_object_noscan(p) {
		return
	}
	for i = 0; i+8 <= size; i += 8 {
		pp := *(*unsafe.Pointer)(add(unsafe.Pointer(base), i))
		if cgoIsGoPointer(pp) && !isPinned(pp) {
			panic(cgoFormatErr(msg, abi.Pointer))
		}
	}
	KeepAlive(p)
	return
}

// A Pinner is a set of Go objects each pinned to a fixed location in
// memory. Objects do not move, so this only keeps them reachable, and permits C to
// store pointers to them. Oracle: pinner.go.
type Pinner struct {
	*pinner
}

type pinner struct {
	refs []unsafe.Pointer
}

// Pin pins a Go object, preventing it from being moved or freed by the garbage
// collector until the [Pinner.Unpin] method has been called.
func (p *Pinner) Pin(pointer any) {
	if p.pinner == nil {
		p.pinner = new(pinner)
		SetFinalizer(p.pinner, func(i *pinner) {
			if len(i.refs) != 0 {
				i.unpin()
				pinnerLeakPanic()
			}
		})
	}
	e := efaceOf(&pointer)
	if e._type == nil {
		panic(errorString("runtime.Pinner: argument is nil"))
	}
	if k := e._type.Kind(); k != abi.Pointer && k != abi.UnsafePointer {
		panic(errorString("runtime.Pinner: argument is not a pointer: " + toRType(e._type).string()))
	}
	if base, _ := rt_object(e.data); base != 0 {
		lock(&pinned.lock)
		if pinned.n == nil {
			pinned.n = make(map[unsafe.Pointer]int)
		}
		pinned.n[unsafe.Pointer(base)]++
		unlock(&pinned.lock)
		p.refs = append(p.refs, unsafe.Pointer(base))
	}
}

// Unpin unpins all pinned objects of the [Pinner].
func (p *Pinner) Unpin() { p.pinner.unpin() }

func (p *pinner) unpin() {
	if p == nil {
		return
	}
	lock(&pinned.lock)
	for _, r := range p.refs {
		if pinned.n[r]--; pinned.n[r] == 0 {
			delete(pinned.n, r)
		}
	}
	unlock(&pinned.lock)
	p.refs = nil
}

// to be able to test that the GC panics when a pinned pointer is leaking, this
// panic function is a variable, that can be overwritten by a test.
var pinnerLeakPanic = func() {
	panic(errorString("runtime.Pinner: found leaking pinned pointer; forgot to call Unpin?"))
}

// pinned counts how often each object is pinned, by its address.
var pinned struct {
	lock mutex
	n    map[unsafe.Pointer]int
}

// isPinned is only called for Go pointers: those outside of the heap point to variables.
func isPinned(ptr unsafe.Pointer) bool {
	base, _ := rt_object(ptr)
	if base == 0 {
		return true
	}
	lock(&pinned.lock)
	n := pinned.n[unsafe.Pointer(base)]
	unlock(&pinned.lock)
	return n > 0
}
