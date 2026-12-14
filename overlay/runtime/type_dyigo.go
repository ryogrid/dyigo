package runtime

import (
	"internal/abi"
	"internal/goarch"
	"internal/runtime/atomic"
	"unsafe"
)

// Offsets in type descriptors are addresses below 2 GiB
// (crates/emit/src/rtype.rs); negative ones are indices of reflectOffs.

func resolveOff(off int32, what string) unsafe.Pointer {
	if off > 0 {
		return unsafe.Pointer(uintptr(off))
	}
	reflectOffsLock()
	res, found := reflectOffs.m[off]
	reflectOffsUnlock()
	if !found {
		println("runtime:", what, off, "is unknown")
		throw("runtime: " + what + " offset out of range")
	}
	return res
}

func resolveNameOff(ptrInModule unsafe.Pointer, off nameOff) name {
	if off == 0 {
		return name{}
	}
	return name{Bytes: (*byte)(resolveOff(int32(off), "name"))}
}

func resolveTypeOff(ptrInModule unsafe.Pointer, off typeOff) *_type {
	if off == 0 {
		return nil
	}
	return (*_type)(resolveOff(int32(off), "type"))
}

func (t rtype) textOff(off textOff) unsafe.Pointer {
	if off == 0 {
		return unsafe.Pointer(abi.FuncPCABIInternal(unreachableMethod))
	}
	return resolveOff(int32(off), "text")
}

// unreachableMethod stands for methods that the compiler found unused.
func unreachableMethod() {
	throw("unreachable method called. linker bug?")
}

func typelinksinit() {}

var moduleToTypelinks struct{}

// moduleTypelinks returns the unnamed types of the program, sorted by string.
func moduleTypelinks(md *moduledata) []*_type {
	p, n := rt_typelinks()
	return unsafe.Slice((**_type)(p), n)
}

var modules = [1]*moduledata{&firstmoduledata}

// The collector calls this while nothing may be allocated.
func activeModules() []*moduledata { return modules[:] }

func reflect_typelinks() ([]unsafe.Pointer, [][]int32) {
	links := moduleTypelinks(nil)
	offs := make([]int32, len(links))
	for i, t := range links {
		offs[i] = int32(uintptr(unsafe.Pointer(t)))
	}
	return []unsafe.Pointer{nil}, [][]int32{offs}
}

func itabsinit() {
	lock(&itabLock)
	p, n := rt_itabs()
	for _, i := range unsafe.Slice((**itab)(p), n) {
		itabAdd(i)
	}
	unlock(&itabLock)
}

func addModuleItabs(md *moduledata) {}

// rtItab is called by generated code for conversions and assertions to
// interface types. It returns nil if typ does not implement inter.
// Each place in the code has a cache with one itab, which can be one for a type
// that does not implement inter, with Fun[0] == 0.
func rtItab(inter *interfacetype, typ *_type, cache **itab) *itab {
	if typ == nil || typ.TFlag&abi.TFlagUncommon == 0 {
		return nil
	}
	m := getitab(inter, typ, true)
	// Places that see several types would change it all the time.
	if *cache == nil || cheaprand()&63 == 0 {
		c := m
		if c == nil {
			c = (*itabTableType)(atomic.Loadp(unsafe.Pointer(&itabTable))).find(inter, typ)
		}
		atomic.StorepNoWB(unsafe.Pointer(cache), unsafe.Pointer(c))
	}
	return m
}

// rtAssertFailed reports a failed assertion to want of an interface value of
// static type static and dynamic type have.
//
//go:linkname rtAssertFailed rt_panic_assert
func rtAssertFailed(static, have, want *_type) {
	if have != nil && want.Kind() == abi.Interface {
		getitab((*interfacetype)(unsafe.Pointer(want)), have, false)
	}
	if want.Kind() == abi.Interface {
		// typeAssert does not know the static type.
		static = nil
	}
	panic(&TypeAssertionError{static, have, want, ""})
}

func reflect_adjustAIXGCDataForRuntime(addr *byte) *byte { return addr }
