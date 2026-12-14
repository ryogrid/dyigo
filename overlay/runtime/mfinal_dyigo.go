package runtime

import (
	"internal/abi"
	"internal/goarch"
	"internal/runtime/atomic"
	"internal/runtime/gc"
	"internal/runtime/sys"
	"unsafe"
)

// Functions of mfinal.go with changes: finalizers are called like other functions, since there is no
// reflectcall.

// SetFinalizer sets the finalizer associated with obj to the provided
// finalizer function. See the oracle's mfinal.go for the complete documentation. The
// only change: finalizer.nret is 0 if the results fit in registers.
func SetFinalizer(obj any, finalizer any) {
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
	if inUserArenaChunk(uintptr(e.data)) {
		// Arena-allocated objects are not eligible for finalizers.
		throw("runtime.SetFinalizer: first argument was allocated into an arena")
	}
	if debug.sbrk != 0 {
		// debug.sbrk never frees memory, so no finalizers run
		// (and we don't have the data structures to record them).
		return
	}

	// find the containing object
	base, span, _ := findObject(uintptr(e.data), 0, 0)

	if base == 0 {
		if isGoPointerWithoutSpan(e.data) {
			return
		}
		throw("runtime.SetFinalizer: pointer not in allocated block")
	}

	// Move base forward if we've got an allocation header.
	if !span.spanclass.noscan() && !heapBitsInSpan(span.elemsize) && span.spanclass.sizeclass() != 0 {
		base += gc.MallocHeaderSize
	}

	if uintptr(e.data) != base {
		// As an implementation detail we allow to set finalizers for an inner byte
		// of an object if it could come from tiny alloc (see mallocgc for details).
		if ot.Elem == nil || ot.Elem.Pointers() || ot.Elem.Size_ >= maxTinySize {
			throw("runtime.SetFinalizer: pointer not at beginning of allocated block")
		}
	}

	f := efaceOf(&finalizer)
	ftyp := f._type
	if ftyp == nil {
		// switch to system stack and remove finalizer
		systemstack(func() {
			removefinalizer(e.data)

			if debug.checkfinalizers != 0 {
				clearFinalizerContext(uintptr(e.data))
				KeepAlive(e.data)
			}
		})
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
	// compute size needed for return parameters
	nret := uintptr(0)
	for _, t := range ft.OutSlice() {
		nret = alignUp(nret, uintptr(t.Align_)) + t.Size_
	}
	nret = alignUp(nret, goarch.PtrSize)
	if !resultsInMemory(ft) {
		nret = 0
	}

	// make sure we have a finalizer goroutine
	createfing()

	callerpc := sys.GetCallerPC()
	systemstack(func() {
		if !addfinalizer(e.data, (*funcval)(f.data), nret, fint, ot) {
			throw("runtime.SetFinalizer: finalizer already set")
		}
		if debug.checkfinalizers != 0 {
			setFinalizerContext(e.data, ot.Elem, callerpc, (*funcval)(f.data).fn)
		}
	})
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

// This is the goroutine that runs all of the finalizers.
func runFinalizers() {
	gp := getg()
	lock(&finlock)
	fing = gp
	unlock(&finlock)

	for {
		lock(&finlock)
		fb := finq
		finq = nil
		if fb == nil {
			gopark(finalizercommit, unsafe.Pointer(&finlock), waitReasonFinalizerWait, traceBlockSystemGoroutine, 1)
			continue
		}
		unlock(&finlock)
		for fb != nil {
			n := fb.cnt
			for i := n; i > 0; i-- {
				f := &fb.fin[i-1]

				if f.fint == nil {
					throw("missing type in finalizer")
				}
				fingStatus.Or(fingRunningFinalizer)
				rt_run_user(true)
				callFinalizer(f)
				rt_run_user(false)
				fingStatus.And(^fingRunningFinalizer)

				// Drop finalizer queue heap references
				// before hiding them from markroot.
				// This also ensures these will be
				// clear if we reuse the finalizer.
				f.fn = nil
				f.arg = nil
				f.ot = nil
				atomic.Store(&fb.cnt, i-1)
			}
			next := fb.next
			lock(&finlock)
			finexecuted += uint64(n)
			fb.next = finc
			finc = fb
			unlock(&finlock)
			fb = next
		}
	}
}

// callFinalizer passes the address of the results as a hidden first parameter if they need memory.
//
//go:noinline
func callFinalizer(f *finalizer) {
	var ret unsafe.Pointer
	if f.nret != 0 {
		ret = mallocgc(f.nret, nil, true)
	}
	fn := unsafe.Pointer(&f.fn)
	switch f.fint.Kind() {
	case abi.Pointer:
		if ret != nil {
			(*(*func(_, _ unsafe.Pointer))(fn))(ret, f.arg)
		} else {
			(*(*func(unsafe.Pointer))(fn))(f.arg)
		}
	case abi.Interface:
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
	default:
		throw("bad type kind in finalizer")
	}
}

// Those of mcleanup.go also tell the scheduler that the goroutine belongs to the program meanwhile
// (isSystemGoroutine).

func (q *cleanupQueue) beginRunningCleanups() {
	q.original_beginRunningCleanups()
	rt_run_user(true)
}

func (q *cleanupQueue) endRunningCleanups() {
	rt_run_user(false)
	q.original_endRunningCleanups()
}

func (q *cleanupQueue) original_beginRunningCleanups()
func (q *cleanupQueue) original_endRunningCleanups()
