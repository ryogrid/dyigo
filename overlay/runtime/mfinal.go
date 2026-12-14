package runtime

import (
	"internal/abi"
	"internal/runtime/atomic"
	"unsafe"
)

// Finalizers, cleanups and weak pointers. crates/rt/src/gc.rs keeps a table of
// objects with such properties. Oracle: mfinal.go, mcleanup.go, mheap.go.

const (
	specialFinalizer = iota
	specialCleanup
	specialWeak
)

// finalizer is the payload of finalizers and cleanups. When its object is found
// unreachable, crates/rt sets arg and links it into a list.
type finalizer struct {
	next *finalizer
	arg  unsafe.Pointer // the object; nil for cleanups
	fn   func()         // the cleanup, or the func value of the finalizer
	fint *_type         // type of the parameter of the finalizer
	ot   *ptrtype       // type of the object
	ret  *functype      // type of the finalizer
}

var fingStarted atomic.Uint32

func createfing() {
	if fingStarted.Load() == 0 && fingStarted.CompareAndSwap(0, 1) {
		goSystem(runfinqs)
	}
}

func gcenable() { goSystem(forcegchelper) }

// runfinqs is the goroutine that runs all finalizers and cleanups.
func runfinqs() {
	for {
		f := (*finalizer)(rt_finalizer_next())
		for f != nil {
			next := f.next
			f.next = nil
			running = f
			rt_run_user(true)
			if f.arg == nil {
				runCleanups()
			} else {
				runFinalizers()
			}
			rt_run_user(false)
			*f = finalizer{}
			f = next
		}
	}
}

// running is for the function that runfinqs calls next.
var running *finalizer

// The names of these show in tracebacks and profiles what the goroutine is doing.

//go:noinline
func runCleanups() {
	fn := running.fn
	running = nil
	fn()
}

//go:noinline
func runFinalizers() {
	f := running
	running = nil
	if resultsInMemory(f.ret) {
		// The address of the results is a hidden first parameter.
		size := uintptr(0)
		for _, t := range f.ret.OutSlice() {
			size = alignUp(size, uintptr(t.Align_)) + t.Size_
		}
		callFinalizer(f, mallocgc(size, nil, true))
		return
	}
	callFinalizer(f, nil)
}

// resultsInMemory reports whether results need more registers than the calling
// convention of generated code has for them.
func resultsInMemory(ft *functype) bool {
	ints, floats := 0, 0
	var count func(t *_type)
	count = func(t *_type) {
		if t.Size_ > 1024 {
			ints++ // the address, see by_address in crates/emit
			return
		}
		switch t.Kind() {
		case abi.Float32, abi.Float64:
			floats++
		case abi.Complex64, abi.Complex128:
			floats += 2
		case abi.String, abi.Interface:
			ints += 2
		case abi.Slice:
			ints += 3
		case abi.Array:
			a := (*arraytype)(unsafe.Pointer(t))
			for i := uintptr(0); i < a.Len && ints <= 3 && floats <= 4; i++ {
				count(a.Elem)
			}
		case abi.Struct:
			for _, f := range (*structtype)(unsafe.Pointer(t)).Fields {
				count(f.Typ)
			}
		default:
			ints++
		}
	}
	for _, t := range ft.OutSlice() {
		count(t)
	}
	return ints > 3 || floats > 4
}

func callFinalizer(f *finalizer, ret unsafe.Pointer) {
	fn := unsafe.Pointer(&f.fn)
	if f.fint.Kind() == abi.Pointer {
		if ret != nil {
			(*(*func(_, _ unsafe.Pointer))(fn))(ret, f.arg)
		} else {
			(*(*func(unsafe.Pointer))(fn))(f.arg)
		}
		return
	}
	e := eface{&f.ot.Type, f.arg}
	ityp := (*interfacetype)(unsafe.Pointer(f.fint))
	if len(ityp.Methods) != 0 {
		// The first word of a non-empty interface is the itab.
		e._type = (*_type)(unsafe.Pointer(assertE2I(ityp, e._type)))
	}
	if ret != nil {
		(*(*func(unsafe.Pointer, any))(fn))(ret, *(*any)(unsafe.Pointer(&e)))
	} else {
		(*(*func(any))(fn))(*(*any)(unsafe.Pointer(&e)))
	}
}

// SetFinalizer sets the finalizer associated with obj to the provided
// finalizer function. See the oracle's mfinal.go for the complete documentation.
func SetFinalizer(obj any, finalizer_ any) {
	e := efaceOf(&obj)
	etyp := e._type
	if etyp == nil {
		throw("runtime.SetFinalizer: first argument is nil")
	}
	if etyp.Kind() != abi.Pointer {
		throw("runtime.SetFinalizer: first argument is " + toRType(etyp).string() + ", not pointer")
	}
	ot := (*ptrtype)(unsafe.Pointer(etyp))
	if ot.Elem == nil {
		throw("nil elem type!")
	}

	// find the containing object
	base, _ := rt_object(e.data)
	if base == 0 {
		if rt_is_static(e.data) {
			return
		}
		throw("runtime.SetFinalizer: pointer not in allocated block")
	}
	if uintptr(e.data) != base {
		throw("runtime.SetFinalizer: pointer not at beginning of allocated block")
	}

	f := efaceOf(&finalizer_)
	ftyp := f._type
	if ftyp == nil {
		rt_special_remove(e.data, specialFinalizer, nil)
		return
	}

	if ftyp.Kind() != abi.Func {
		throw("runtime.SetFinalizer: second argument is " + toRType(ftyp).string() + ", not a function")
	}
	ft := (*functype)(unsafe.Pointer(ftyp))
	if ft.IsVariadic() {
		throw("runtime.SetFinalizer: cannot pass " + toRType(etyp).string() + " to finalizer " + toRType(ftyp).string() + " because dotdotdot")
	}
	if ft.InCount != 1 {
		throw("runtime.SetFinalizer: cannot pass " + toRType(etyp).string() + " to finalizer " + toRType(ftyp).string())
	}
	fint := ft.InSlice()[0]
	switch {
	case fint == etyp:
		// ok - same type
		goto okarg
	case fint.Kind() == abi.Pointer:
		if (fint.Uncommon() == nil || etyp.Uncommon() == nil) && (*ptrtype)(unsafe.Pointer(fint)).Elem == ot.Elem {
			// ok - not same type, but both pointers,
			// one or the other is unnamed, and same element type, so assignable.
			goto okarg
		}
	case fint.Kind() == abi.Interface:
		ityp := (*interfacetype)(unsafe.Pointer(fint))
		if len(ityp.Methods) == 0 {
			// ok - satisfies empty interface
			goto okarg
		}
		if itab := assertE2I2(ityp, efaceOf(&obj)._type); itab != nil {
			goto okarg
		}
	}
	throw("runtime.SetFinalizer: cannot pass " + toRType(etyp).string() + " to finalizer " + toRType(ftyp).string())
okarg:
	createfing()
	p := &finalizer{fint: fint, ot: ot, ret: ft}
	*(*unsafe.Pointer)(unsafe.Pointer(&p.fn)) = f.data
	if !rt_special_add(e.data, specialFinalizer, unsafe.Pointer(p)) {
		throw("runtime.SetFinalizer: finalizer already set")
	}
}

// AddCleanup attaches a cleanup function to ptr. Some time after ptr is no longer
// reachable, the runtime will call cleanup(arg) in a separate goroutine.
// See the oracle's mcleanup.go for the complete documentation.
func AddCleanup[T, S any](ptr *T, cleanup func(S), arg S) Cleanup {
	if ptr == nil {
		panic("runtime.AddCleanup: ptr is nil")
	}

	// Check that arg is not equal to ptr.
	argType := abi.TypeOf(arg)
	var argp unsafe.Pointer
	if kind := argType.Kind(); kind == abi.Pointer || kind == abi.UnsafePointer {
		argp = *((*unsafe.Pointer)(unsafe.Pointer(&arg)))
		if unsafe.Pointer(ptr) == argp {
			panic("runtime.AddCleanup: ptr is equal to arg, cleanup will never run")
		}
	}

	// Find the containing object.
	base, size := rt_object(unsafe.Pointer(ptr))
	if base == 0 {
		if rt_is_static(unsafe.Pointer(ptr)) {
			// Cleanup is a noop.
			return Cleanup{}
		}
		panic("runtime.AddCleanup: ptr not in allocated block")
	}
	if uintptr(argp) >= base && uintptr(argp) < base+size {
		panic("runtime.AddCleanup: ptr is within arg, cleanup will never run")
	}

	// Check that the cleanup function doesn't close over the pointer.
	if cbase, csize := rt_object(*(*unsafe.Pointer)(unsafe.Pointer(&cleanup))); cbase != 0 {
		for p := cbase; p < cbase+csize; p += 8 {
			if v := *(*uintptr)(unsafe.Pointer(p)); v >= base && v < base+size {
				panic("runtime.AddCleanup: cleanup function closes over ptr, cleanup will never run")
			}
		}
	}

	createfing()
	f := &finalizer{fn: func() { cleanup(arg) }}
	rt_special_add(unsafe.Pointer(ptr), specialCleanup, unsafe.Pointer(f))
	// The payload stays allocated as long as it is registered, so that its
	// address is an identifier.
	return Cleanup{id: uint64(uintptr(unsafe.Pointer(f))), ptr: uintptr(unsafe.Pointer(ptr))}
}

// Cleanup is a handle to a cleanup call for a specific object.
type Cleanup struct {
	id  uint64
	ptr uintptr
}

// Stop cancels the cleanup call. Stop will have no effect if the cleanup call
// has already been queued for execution (because ptr became unreachable).
// To guarantee that Stop removes the cleanup function, the caller must ensure
// that the pointer that was passed to AddCleanup is reachable across the call to Stop.
func (c Cleanup) Stop() {
	if c.id != 0 {
		rt_special_remove(unsafe.Pointer(c.ptr), specialCleanup, unsafe.Pointer(uintptr(c.id)))
	}
}

func blockUntilEmpty(timeout int64) bool {
	start := nanotime()
	for nanotime()-start < timeout {
		if rt_finalizers_idle() {
			return true
		}
		Gosched()
	}
	return false
}

//go:linkname blockUntilEmptyFinalizerQueue
func blockUntilEmptyFinalizerQueue(timeout int64) bool { return blockUntilEmpty(timeout) }

//go:linkname unique_runtime_blockUntilEmptyCleanupQueue unique.runtime_blockUntilEmptyCleanupQueue
func unique_runtime_blockUntilEmptyCleanupQueue(timeout int64) bool { return blockUntilEmpty(timeout) }

//go:linkname sync_test_runtime_blockUntilEmptyCleanupQueue sync_test.runtime_blockUntilEmptyCleanupQueue
func sync_test_runtime_blockUntilEmptyCleanupQueue(timeout int64) bool {
	return blockUntilEmpty(timeout)
}

// A weak pointer is represented by a handle: a word that holds the address
// until the collector clears it.

//go:linkname internal_weak_runtime_registerWeakPointer weak.runtime_registerWeakPointer
func internal_weak_runtime_registerWeakPointer(p unsafe.Pointer) unsafe.Pointer {
	if h := rt_special_get(p, specialWeak); h != nil {
		return h
	}
	h := new(atomic.Uintptr)
	h.Store(uintptr(p))
	if !rt_special_add(p, specialWeak, unsafe.Pointer(h)) {
		return rt_special_get(p, specialWeak)
	}
	return unsafe.Pointer(h)
}

//go:linkname internal_weak_runtime_makeStrongFromWeak weak.runtime_makeStrongFromWeak
func internal_weak_runtime_makeStrongFromWeak(u unsafe.Pointer) unsafe.Pointer {
	return unsafe.Pointer((*atomic.Uintptr)(u).Load())
}
