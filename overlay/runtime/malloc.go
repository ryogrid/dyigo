package runtime

import (
	"internal/abi"
	"internal/runtime/math"
	"unsafe"
)

func mallocgc(size uintptr, typ *_type, needzero bool) unsafe.Pointer {
	return rt_alloc(size, typ == nil || !typ.Pointers())
}

func persistentalloc(size, align uintptr, sysStat *sysMemStat) unsafe.Pointer {
	if align == 0 {
		align = 8
	}
	return rt_persistentalloc(size, align)
}

//go:linkname newobject
func newobject(typ *_type) unsafe.Pointer {
	return mallocgc(typ.Size_, typ, true)
}

//go:linkname maps_newobject internal/runtime/maps.newobject
func maps_newobject(typ *_type) unsafe.Pointer {
	return newobject(typ)
}

//go:linkname reflect_unsafe_New reflect.unsafe_New
func reflect_unsafe_New(typ *_type) unsafe.Pointer {
	return mallocgc(typ.Size_, typ, true)
}

//go:linkname reflectlite_unsafe_New internal/reflectlite.unsafe_New
func reflectlite_unsafe_New(typ *_type) unsafe.Pointer {
	return mallocgc(typ.Size_, typ, true)
}

//go:linkname newarray
func newarray(typ *_type, n int) unsafe.Pointer {
	if n == 1 {
		return mallocgc(typ.Size_, typ, true)
	}
	mem, overflow := math.MulUintptr(typ.Size_, uintptr(n))
	if overflow || mem > maxAlloc || n < 0 {
		panic(plainError("runtime: allocation size out of range"))
	}
	return mallocgc(mem, typ, true)
}

//go:linkname reflect_unsafe_NewArray reflect.unsafe_NewArray
func reflect_unsafe_NewArray(typ *_type, n int) unsafe.Pointer {
	return newarray(typ, n)
}

//go:linkname maps_newarray internal/runtime/maps.newarray
func maps_newarray(typ *_type, n int) unsafe.Pointer {
	return newarray(typ, n)
}

//go:linkname reflect_verifyNotInHeapPtr reflect.verifyNotInHeapPtr
func reflect_verifyNotInHeapPtr(p uintptr) bool {
	base, _ := rt_object(unsafe.Pointer(p))
	// Conversion to a pointer is ok as long as it is not in the heap or a
	// value that the collector rejects.
	return base == 0 && p != ^uintptr(0)
}

// KeepAlive marks its argument as currently reachable.
// This ensures that the object is not freed, and its finalizer is not run,
// before the point in the program where KeepAlive is called.
//
// See the oracle's mfinal.go for the complete documentation.
func KeepAlive(x any) {
	if cgoAlwaysFalse {
		println(x)
	}
}

var _ abi.Type
