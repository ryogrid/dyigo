package runtime

import (
	"internal/goarch"
	"internal/runtime/atomic"
	"internal/runtime/syscall/linux"
	"unsafe"
)

// The allocator and the collector are the official files. This file has what they need of others,
// and replaces their functions where stacks are concerned: these are scanned conservatively, do not
// move and are not allocated from the heap. See design/04-runtime.md.

// moduledata describes the static data of the program. Variables of Go, Rust and C are mixed.
// data to edata contains all variables with pointers, which gcdatamask marks. bss is empty.
type moduledata struct {
	noptrdata, enoptrdata uintptr // all memory of the executable
	data, edata           uintptr
	bss, ebss             uintptr
	noptrbss, enoptrbss   uintptr
	end                   uintptr

	gcdatamask, gcbssmask bitvector

	next *moduledata
}

var firstmoduledata moduledata

// Information from the compiler about stack frames, or here, about static data.
type bitvector struct {
	n        int32 // # of bits
	bytedata *uint8
}

// root is struct Root of crates/rt: a variable that contains pointers. It is an array of n elements
// of the given size, whose words with a bit in mask are pointers.
type root struct {
	p    uintptr
	size uintptr
	n    uintptr
	mask *uint8
}

//go:linkname rt_roots rt_roots
func rt_roots() (p *root, n int)

//go:linkname rt_static_data rt_static_data
func rt_static_data() (start, end uintptr)

// modulesinit builds the mask of all variables.
func modulesinit() {
	md := &firstmoduledata
	md.noptrdata, md.enoptrdata = rt_static_data()
	p, n := rt_roots()
	roots := unsafe.Slice(p, n)
	if n == 0 {
		return
	}
	md.data = ^uintptr(0)
	for i := range roots {
		r := &roots[i]
		md.data = min(md.data, r.p)
		md.edata = max(md.edata, r.p+r.n*r.size)
	}
	// A byte of the mask has the bits of 8 words.
	md.data = alignDown(md.data, 8*goarch.PtrSize)
	md.edata = alignUp(md.edata, goarch.PtrSize)
	words := (md.edata - md.data) / goarch.PtrSize
	md.gcdatamask = bitvector{int32(words), (*uint8)(persistentalloc(divRoundUp(words, 8), 0, &memstats.other_sys))}
	for i := range roots {
		r := &roots[i]
		word := (r.p - md.data) / goarch.PtrSize
		for range r.n {
			for w := range r.size / goarch.PtrSize {
				if *addb(r.mask, w/8)>>(w%8)&1 != 0 {
					*addb(md.gcdatamask.bytedata, (word+w)/8) |= 1 << ((word + w) % 8)
				}
			}
			word += r.size / goarch.PtrSize
		}
	}
}

// ---- roots of the scheduler and stacks

// markrootFreeGStacks is the job that frees stacks of dead goroutines in the oracle. That is
// not a part of a collection here, since it can take many system calls. In its place, this scans the
// structures of crates/rt, which are not in the heap. Pointers are written to them with barriers, as to
// global variables.
func markrootFreeGStacks() {
	gcw := &getg().m.p.ptr().gcw
	for _, pp := range rt_all_ps() {
		scanConservative(uintptr(unsafe.Pointer(pp)), unsafe.Offsetof(pp.runSafePointFn), nil, gcw, nil)
	}
	lock(&sched.lock)
	for mp := allm; mp != nil; mp = mp.alllink {
		scanConservative(uintptr(unsafe.Pointer(mp)), unsafe.Offsetof(mp.createstack), nil, gcw, nil)
	}
	unlock(&sched.lock)
}

//go:cgo_import_static rt_allm
//go:linkname allm rt_allm
var allm *m

// rt_all_ps returns also those Ps that are not in use at present.
func rt_all_ps() []*p {
	return unsafe.Slice(unsafe.SliceData(allp), cap(allp))
}

type stackScanState struct {
	stack stack
}

func (s *stackScanState) putPtr(p uintptr, conservative bool) {}

func scanframeworker() {}

// scanstack scans gp's stack, greying all pointers found on the stack.
//
// gp is suspended: all registers are on its stack, or in gp if it is in a system call. LLVM does not
// tell what is live, so everything is scanned conservatively.
//
//go:nowritebarrier
//go:systemstack
func scanstack(gp *g, gcw *gcWork) int64 {
	if readgstatus(gp)&_Gscan == 0 {
		print("runtime:scanstack: gp=", gp, ", goid=", gp.goid, ", gp->atomicstatus=", hex(readgstatus(gp)), "\n")
		throw("scanstack - bad status")
	}

	switch readgstatus(gp) &^ _Gscan {
	default:
		print("runtime: gp=", gp, ", goid=", gp.goid, ", gp->atomicstatus=", readgstatus(gp), "\n")
		throw("mark - bad status")
	case _Gdead, _Gdeadextra:
		return 0
	case _Grunning:
		print("runtime: gp=", gp, ", goid=", gp.goid, ", gp->atomicstatus=", readgstatus(gp), "\n")
		throw("scanstack: goroutine not stopped")
	case _Grunnable, _Gsyscall, _Gwaiting, _Gleaked:
		// ok
	}

	if gp == getg() {
		throw("can't scan our own stack")
	}

	var sp uintptr
	if gp.syscallsp != 0 {
		sp = gp.syscallsp // If in a system call this is the stack pointer.
	} else {
		sp = gp.sched.sp
	}
	scannedSize := gp.stack.hi - sp

	// Keep statistics for initial stack size calculation.
	p := getg().m.p.ptr()
	p.scannedStackSize += uint64(scannedSize)
	p.scannedStacks++

	if useCheckmark {
		scanMarked(sp, scannedSize, gcw)
		scanMarked(uintptr(unsafe.Pointer(gp)), gsize, gcw)
		return 0
	}
	scanConservative(sp, scannedSize, nil, gcw, nil)
	scanConservative(uintptr(unsafe.Pointer(gp)), gsize, nil, gcw, nil)
	return int64(scannedSize)
}

// scanMarked is scanConservative for the check that all reachable objects are marked. It passes over
// objects that are not marked: frames have slots that are not initialised, and after the stack has been
// scanned, new frames can contain pointers to dead objects which earlier ones left there.
func scanMarked(b, n uintptr, gcw *gcWork) {
	for i := uintptr(0); i < n; i += goarch.PtrSize {
		val := *(*uintptr)(unsafe.Pointer(b + i))
		span := spanOfHeap(val)
		if span == nil {
			continue
		}
		idx := span.objIndex(val)
		if span.isFreeOrNewlyAllocated(idx) || !span.markBitsForIndex(idx).isMarked() {
			continue
		}
		greyobject(span.base()+idx*span.elemsize, b, i, span, gcw, idx)
	}
}

//go:cgo_import_static rt_gsize
//go:linkname gsize rt_gsize
var gsize uintptr // sizeof(struct G) in crates/rt

type suspendGState struct {
	g *g

	// dead indicates the goroutine was not suspended because it
	// is dead. This goroutine could be reused after the dead
	// state was observed, so the caller must not assume that it
	// remains dead.
	dead bool

	// stopped indicates that this suspendG transitioned the G to
	// _Gwaiting via g.preemptStop and thus is responsible for
	// readying it when done.
	stopped bool
}

// suspendG is that of the oracle without asynchronous preemption: instead of sending signals, it
// repeats the request.
//
//go:systemstack
func suspendG(gp *g) suspendGState {
	if mp := getg().m; mp.curg != nil && readgstatus(mp.curg) == _Grunning {
		// Since we're on the system stack of this M, the user
		// G is stuck at an unsafe point. If another goroutine
		// were to try to preempt m.curg, it could deadlock.
		throw("suspendG from non-preemptible goroutine")
	}

	// See https://golang.org/cl/21503 for justification of the yield delay.
	const yieldDelay = 10 * 1000
	var nextYield int64

	// Drive the goroutine to a preemption point.
	stopped := false
	var nextPreemptM int64
	for i := 0; ; i++ {
		switch s := readgstatus(gp); s {
		default:
			if s&_Gscan != 0 {
				// Someone else is suspending it. Wait
				// for them to finish.
				break
			}

			dumpgstatus(gp)
			throw("invalid g status")

		case _Gdead, _Gdeadextra:
			// Nothing to suspend.
			//
			// preemptStop may need to be cleared, but
			// doing that here could race with goroutine
			// reuse. Instead, goexit0 clears it.
			return suspendGState{dead: true}

		case _Gpreempted:
			// We (or someone else) suspended the G. Claim
			// ownership of it by transitioning it to
			// _Gwaiting.
			if !casGFromPreempted(gp, _Gpreempted, _Gwaiting) {
				break
			}

			// We stopped the G, so we have to ready it later.
			stopped = true

			s = _Gwaiting
			fallthrough

		case _Grunnable, _Gsyscall, _Gwaiting, _Gleaked:
			// Claim goroutine by setting scan bit.
			// This may race with execution or readying of gp.
			// The scan bit keeps it from transition state.
			if !castogscanstatus(gp, s, s|_Gscan) {
				break
			}

			// Clear the preemption request. It's safe to
			// reset the stack guard because we hold the
			// _Gscan bit and thus own the stack.
			gp.preemptStop = false
			gp.preempt = false
			rt_reset_guard(gp)

			// The goroutine was already at a safe-point
			// and we've now locked that in.
			return suspendGState{g: gp, stopped: stopped}

		case _Grunning:
			// Optimization: if there is already a pending preemption request
			// (from the previous loop iteration), don't bother with the atomics.
			if now := nanotime(); gp.preemptStop && gp.preempt && gp.stackguard0 == stackPreempt && now < nextPreemptM {
				break
			} else {
				// Temporarily block state transitions.
				if !castogscanstatus(gp, _Grunning, _Gscanrunning) {
					break
				}

				// Request synchronous preemption.
				gp.preemptStop = true
				gp.preempt = true
				gp.stackguard0 = stackPreempt
				rt_preemptg(gp)

				casfrom_Gscanstatus(gp, _Gscanrunning, _Grunning)
				nextPreemptM = now + 10*yieldDelay
			}
		}

		if i == 0 {
			nextYield = nanotime() + yieldDelay
		}
		if nanotime() < nextYield {
			procyield(10)
		} else {
			osyield()
			nextYield = nanotime() + yieldDelay/2
		}
	}
}

// resumeG undoes the effects of suspendG, allowing the suspended
// goroutine to continue from its current safe-point.
func resumeG(state suspendGState) {
	if state.dead {
		// We didn't actually stop anything.
		return
	}

	gp := state.g
	switch s := readgstatus(gp); s {
	default:
		dumpgstatus(gp)
		throw("unexpected g status")

	case _Grunnable | _Gscan,
		_Gwaiting | _Gscan,
		_Gleaked | _Gscan,
		_Gsyscall | _Gscan:
		casfrom_Gscanstatus(gp, s, s&^_Gscan)
	}

	if state.stopped {
		// We stopped it, so we need to re-schedule it.
		ready(gp, 0, true)
	}
}

//go:linkname rt_reset_guard rt_reset_guard
func rt_reset_guard(gp *g)

func dumpgstatus(gp *g) {
	thisg := getg()
	print("runtime:   gp: gp=", gp, ", goid=", gp.goid, ", gp->atomicstatus=", readgstatus(gp), "\n")
	print("runtime: getg:  g=", thisg, ", goid=", thisg.goid, ",  g->atomicstatus=", readgstatus(thisg), "\n")
}

var startingStackSize uint32 = fixedStack

func gcComputeStartingStackSize()  {}
func freeStackSpans()              { rt_free_stacks() }
func stackcache_clear(c *mcache)   {}

//go:linkname rt_free_stacks rt_free_stacks
func rt_free_stacks()

// GC runs a garbage collection and blocks the caller until the
// garbage collection is complete. It may also block the entire
// program.
//
// Programs expect it to find what goroutines no longer use, even those that have only just been woken
// or are about to end, since the oracle knows which variables are live. So this first waits for
// them, see settle in crates/rt/src/proc.rs, and clears the stack below it.
func GC() {
	rt_settle()
	rt_clear_below()

	// We consider a cycle to be: sweep termination, mark, mark
	// termination, and sweep. This function shouldn't return
	// until a full cycle has been completed, from beginning to
	// end. Hence, we always want to finish up the current cycle
	// and start a new one. That means:
	//
	// 1. In sweep termination, mark, or mark termination of cycle
	// N, wait until mark termination N completes and transitions
	// to sweep N.
	//
	// 2. In sweep N, help with sweep N.
	//
	// At this point we can begin a full cycle N+1.
	//
	// 3. Trigger cycle N+1 by starting sweep termination N+1.
	//
	// 4. Wait for mark termination N+1 to complete.
	//
	// 5. Help with sweep N+1 until it's done.
	//
	// This all has to be written to deal with the fact that the
	// GC may move ahead on its own. For example, when we block
	// until mark termination N, we may wake up in cycle N+2.

	// Wait until the current sweep termination, mark, and mark
	// termination complete.
	n := work.cycles.Load()
	gcWaitOnMark(n)

	// We're now in sweep N or later. Trigger GC cycle N+1, which
	// will first finish sweep N if necessary and then enter sweep
	// termination N+1.
	gcStart(gcTrigger{kind: gcTriggerCycle, n: n + 1})

	// Wait for mark termination N+1 to complete.
	gcWaitOnMark(n + 1)

	// Finish sweep N+1 before returning. We do this both to
	// complete the cycle and because runtime.GC() is often used
	// as part of tests and benchmarks to get the system into a
	// relatively stable and isolated state.
	for work.cycles.Load() == n+1 && sweepone() != ^uintptr(0) {
		Gosched()
	}

	// Callers may assume that the heap profile reflects the
	// just-completed cycle when this returns (historically this
	// happened because this was a STW GC), but right now the
	// profile still reflects mark termination N, not N+1.
	//
	// As soon as all of the sweep frees from cycle N+1 are done,
	// we can go ahead and publish the heap profile.
	//
	// First, wait for sweeping to finish. (We know there are no
	// more spans on the sweep queue, but we may be concurrently
	// sweeping spans, so we have to wait.)
	for work.cycles.Load() == n+1 && !isSweepDone() {
		Gosched()
	}

	// Now we're really done with sweeping, so we can publish the
	// stable heap profile. Only do this if we haven't already hit
	// another mark termination.
	mp := acquirem()
	cycle := work.cycles.Load()
	if cycle == n+1 || (gcphase == _GCmark && cycle == n+2) {
		mProf_PostSweep()
	}
	releasem(mp)
}

//go:linkname rt_clear_below rt_clear_below
func rt_clear_below()

//go:linkname rt_settle rt_settle
func rt_settle()

// pointerMask returns the GC pointer mask for the object pointed to by ep, for tests. Unlike the
// oracle's, it does not know stacks.
func pointerMask(ep any) (mask []byte) {
	e := *efaceOf(&ep)
	p := e.data
	t := e._type

	var et *_type
	if t.Kind() != abi_Pointer {
		throw("bad argument to pointerMask: expected type to be a pointer to the value type whose mask is being queried")
	}
	et = (*ptrtype)(unsafe.Pointer(t)).Elem

	// data
	for _, datap := range activeModules() {
		if datap.data <= uintptr(p) && uintptr(p) < datap.edata {
			bitmap := datap.gcdatamask.bytedata
			n := et.Size_
			mask = make([]byte, n/goarch.PtrSize)
			for i := uintptr(0); i < n; i += goarch.PtrSize {
				off := (uintptr(p) + i - datap.data) / goarch.PtrSize
				mask[i/goarch.PtrSize] = (*addb(bitmap, off/8) >> (off % 8)) & 1
			}
			return
		}
	}

	// heap
	if base, s, _ := findObject(uintptr(p), 0, 0); base != 0 {
		if s.spanclass.noscan() {
			return nil
		}
		limit := base + s.elemsize

		// Move the base up to the iterator's start, because
		// we want to hide evidence of a malloc header from the
		// caller.
		tp := s.typePointersOfUnchecked(base)
		base = tp.addr

		// Unroll the full bitmap the GC would actually observe.
		maskFromHeap := make([]byte, (limit-base)/goarch.PtrSize)
		for {
			var addr uintptr
			if tp, addr = tp.next(limit); addr == 0 {
				break
			}
			maskFromHeap[(addr-base)/goarch.PtrSize] = 1
		}
		for i := len(maskFromHeap); i > 0; i-- {
			if maskFromHeap[i-1] != 0 {
				return maskFromHeap[:i]
			}
		}
		return maskFromHeap[:0]
	}
	return
}

const abi_Pointer = 22 // abi.Pointer

// ---- memory of the system; see sys_linux_amd64.s and defs_linux_amd64.go

const (
	_ENOMEM = 12

	_PROT_NONE  = 0x0
	_PROT_READ  = 0x1
	_PROT_WRITE = 0x2

	_MAP_ANON    = 0x20
	_MAP_PRIVATE = 0x2
	_MAP_FIXED   = 0x10

	_MADV_DONTNEED   = 0x4
	_MADV_FREE       = 0x8
	_MADV_HUGEPAGE   = 0xe
	_MADV_NOHUGEPAGE = 0xf
	_MADV_COLLAPSE   = 0x19

	_SYS_mmap    = 9
	_SYS_munmap  = 11
	_SYS_madvise = 28
)

//go:nosplit
func mmap(addr unsafe.Pointer, n uintptr, prot, flags, fd int32, off uint32) (unsafe.Pointer, int) {
	p, _, e := linux.Syscall6(_SYS_mmap, uintptr(addr), n, uintptr(prot), uintptr(flags), uintptr(fd), uintptr(off))
	if e != 0 {
		return nil, int(e)
	}
	return unsafe.Pointer(p), 0
}

//go:nosplit
func munmap(addr unsafe.Pointer, n uintptr) {
	if _, _, e := linux.Syscall6(_SYS_munmap, uintptr(addr), n, 0, 0, 0, 0); e != 0 {
		throw("munmap failed")
	}
}

// return value is only set on linux to be used in osinit().
//
//go:nosplit
func madvise(addr unsafe.Pointer, n uintptr, flags int32) int32 {
	_, _, e := linux.Syscall6(_SYS_madvise, uintptr(addr), n, uintptr(flags), 0, 0, 0)
	return -int32(e)
}

//go:nosplit
func mprotect(addr unsafe.Pointer, n uintptr, prot int32) (ret int32, errno int32) {
	_, _, e := linux.Syscall6(linux.SYS_MPROTECT, uintptr(addr), n, uintptr(prot), 0, 0, 0)
	if e != 0 {
		return -1, int32(e)
	}
	return 0, 0
}

//go:nosplit
func open(name *byte, mode, perm int32) int32 {
	fd, _, e := linux.Syscall6(2, uintptr(unsafe.Pointer(name)), uintptr(mode), uintptr(perm), 0, 0, 0)
	if e != 0 {
		return -1
	}
	return int32(fd)
}

//go:nosplit
func closefd(fd int32) int32 {
	linux.Syscall6(3, uintptr(fd), 0, 0, 0, 0, 0)
	return 0
}

// ---- stress

// gcstress starts a collection at every allocation, unless one is in progress. Set by DYIGO_GCSTRESS.
// With GODEBUG=gccheckmark=1, each collection then checks that it has marked all reachable objects,
// which tests write barriers. With GODEBUG=gcstoptheworld=1, the program does not run during
// collections, which tests whether stacks and registers are scanned completely.
var gcstress bool

func gcstressinit() {
	if s := gogetenv("DYIGO_GCSTRESS"); s != "" && s != "0" {
		gcstress = true
		debug.malloc = true // allocations call postMallocgcDebug
	}
}

// postMallocgcDebug is that of malloc.go with gcstress.
func postMallocgcDebug(x unsafe.Pointer, elemsize uintptr, typ *_type) {
	if inittrace.active && inittrace.id == getg().goid {
		// Init functions are executed sequentially in a single goroutine.
		inittrace.bytes += uint64(elemsize)
	}

	if traceAllocFreeEnabled() {
		trace := traceAcquire()
		if trace.ok() {
			trace.HeapObjectAlloc(uintptr(x), typ)
			traceRelease(trace)
		}
	}

	// N.B. elemsize == 0 indicates a tiny allocation, since no new slot was
	// allocated to fulfill this call to mallocgc. This means checkfinalizer
	// will only flag an error if there is actually any risk. If an allocation
	// has the tiny block to itself, it will not get flagged, because we won't
	// mark the block as a tiny block.
	if debug.checkfinalizers != 0 && elemsize == 0 {
		setTinyBlockContext(unsafe.Pointer(alignDown(uintptr(x), maxTinySize)))
	}

	if gcstress {
		gcStart(gcTrigger{kind: gcTriggerCycle, n: work.cycles.Load() + 1})
	}
}

// ---- functions and lines, for messages

func findfunc(pc uintptr) *funcInfo { return (*funcInfo)(unsafe.Pointer(FuncForPC(pc))) }
func (f *funcInfo) valid() bool     { return f != nil }
func (f *funcInfo) entry() uintptr  { return f.entryPC }
func funcname(f *funcInfo) string {
	if f == nil {
		return ""
	}
	return funcNameForPrint(f.name)
}
func funcline(f *funcInfo, pc uintptr) (file string, line int32) {
	file, l := (*Func)(unsafe.Pointer(f)).FileLine(pc)
	return file, int32(l)
}

// ---- what else is not there

// zerobase is the base address for all 0-byte allocations.
//
//go:cgo_import_static rt_zerobase
//go:linkname zerobase rt_zerobase
var zerobase uintptr

// mcache0 is the cache of allocations before there are Ps.
var mcache0 *mcache

const stackForceMove = ^uintptr(0) // stacks do not move

func addSecret(p unsafe.Pointer, size uintptr) {}

func sbrk0() uintptr                            { return 0 }
func eraseSecretsSignalStk()                    {}
func xRegInitAlloc()                            {}

func traceEnabled() bool                        { return false }

var faketime int64

var trace struct{ lock mutex }

var allglock mutex // a Rust lock protects allgs, whose elements do not change

// clearpools is that of mgc.go, where the sudogs are in sched.
func clearpools() {
	// clear sync.Pools
	if poolcleanup != nil {
		poolcleanup()
	}

	// clear boringcrypto caches
	for _, p := range boringCaches {
		atomicstorep(p, nil)
	}

	// Clear central sudog cache.
	// Leave per-P caches alone, they have strictly bounded size.
	// Disconnect cached list before dropping it on the floor,
	// so that a dangling ref to one entry does not pin all of them.
	lock(&sudogs.lock)
	var sg, sgnext *sudog
	for sg = sudogs.cache; sg != nil; sg = sgnext {
		sgnext = sg.next
		sg.next = nil
	}
	sudogs.cache = nil
	unlock(&sudogs.lock)
}

var _ atomic.Uint32
