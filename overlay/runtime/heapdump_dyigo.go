package runtime

import (
	"internal/goarch"
	"unsafe"
)

// Heap dumps. The only difference from the oracle's: the stack of a goroutine is dumped as one frame, every word of
// which can be a pointer, since neither the frames nor their variables are known to the runtime.

func dumpgoroutine(gp *g) {
	sp := gp.sched.sp
	if gp.syscallsp != 0 {
		sp = gp.syscallsp
	}
	dumpint(tagGoroutine)
	dumpint(uint64(uintptr(unsafe.Pointer(gp))))
	dumpint(uint64(sp))
	dumpint(gp.goid)
	dumpint(uint64(gp.gopc))
	dumpint(uint64(readgstatus(gp)))
	dumpbool(rt_is_system(gp))
	dumpbool(false) // isbackground
	dumpint(uint64(gp.waitsince))
	dumpstr(gp.waitreason.String())
	dumpint(0) // context
	dumpint(uint64(uintptr(unsafe.Pointer(gp.m))))
	dumpint(0) // defer records are on the stack
	dumpint(0) // and so are panics

	dumpint(tagStackFrame)
	dumpint(uint64(sp))
	dumpint(0) // depth
	dumpint(0) // no child
	dumpmemrange(unsafe.Pointer(sp), gp.stack.hi-sp)
	dumpint(uint64(gp.startpc))
	dumpint(uint64(gp.startpc))
	dumpint(uint64(gp.startpc))
	dumpstr("stack")
	for off := uintptr(0); off < gp.stack.hi-sp; off += goarch.PtrSize {
		dumpint(fieldKindPtr)
		dumpint(uint64(off))
	}
	dumpint(fieldKindEol)
}

//go:linkname rt_is_system rt_is_system
func rt_is_system(gp *g) bool

func dumpframe() {}

// dump kinds & offsets of interesting fields in bv.
func dumpbv(cbv *bitvector, offset uintptr) {
	for i := uintptr(0); i < uintptr(cbv.n); i++ {
		if *addb(cbv.bytedata, i/8)>>(i%8)&1 == 1 {
			dumpint(fieldKindPtr)
			dumpint(uint64(offset + i*goarch.PtrSize))
		}
	}
}

func dumpms() {
	for mp := allm; mp != nil; mp = mp.alllink {
		dumpint(tagOSThread)
		dumpint(uint64(uintptr(unsafe.Pointer(mp))))
		dumpint(uint64(mp.id))
		dumpint(rt_procid(mp))
	}
}

//go:linkname rt_procid rt_procid
func rt_procid(mp *m) uint64
