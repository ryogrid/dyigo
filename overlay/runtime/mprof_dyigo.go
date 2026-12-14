package runtime

import (
	"internal/profilerecord"
	"internal/runtime/atomic"
	"unsafe"
)

// Parts of mprof.go. Stacks are walked by crates/rt, and profiles of goroutines are made with the world
// stopped.

func goroutineProfileWithLabelsConcurrent(p []profilerecord.StackRecord, labels []unsafe.Pointer) (n int, ok bool) {
	stacks, lbl, n := goroutineStacks(len(p), int(debug.profstackdepth))
	if n > len(p) {
		return n, false
	}
	for i := range stacks {
		p[i].Stack = stacks[i]
	}
	copy(labels, lbl)
	return n, true
}

func goroutineProfileWithLabelsSync(p []profilerecord.StackRecord, labels []unsafe.Pointer) (n int, ok bool) {
	return goroutineProfileWithLabelsConcurrent(p, labels)
}

func tryRecordGoroutineProfile(gp1 *g, pcbuf []uintptr, yield func()) {
	throw("tryRecordGoroutineProfile")
}
func doRecordGoroutineProfile(gp1 *g, pcbuf []uintptr) {}

// The thread creation profile has no stacks in the oracle either.
func threadCreateProfileInternal(size int, copyFn func(profilerecord.StackRecord)) (n int, ok bool) {
	n = rt_threads()
	if n <= size {
		ok = true
		for range n {
			copyFn(profilerecord.StackRecord{Stack: make([]uintptr, 0)})
		}
	}
	return
}

// SetCPUProfileRate sets the CPU profiling rate to hz samples per second.
func SetCPUProfileRate(hz int) {
	if hz > 0 {
		throw("CPU profiles are not implemented")
	}
}

//go:linkname pprof_cyclesPerSecond runtime/pprof.runtime_cyclesPerSecond
func pprof_cyclesPerSecond() int64 { return ticksPerSecond() }

// CPUProfile panics.
func CPUProfile() []byte { panic("CPUProfile no longer available") }

// profilealloc resets the current mcache's nextSample counter and
// records a memory profile sample. It is also called when the rate changes to 0: then nothing is
// recorded here, since the first look at a stack reads the debug information of the program, which takes
// milliseconds.
func profilealloc(mp *m, x unsafe.Pointer, size uintptr) {
	c := getMCache(mp)
	if c == nil {
		throw("profilealloc called without a P or outside bootstrapping")
	}
	c.memProfRate = MemProfileRate
	c.nextSample = nextSample()
	if MemProfileRate != 0 {
		mProf_Malloc(mp, x, size)
	}
}

func saveblockevent(cycles, rate int64, skip int, which bucketType) {
	if debug.profstackdepth == 0 {
		// profstackdepth is set to 0 by the user, so mp.profStack is nil and we
		// can't record a stack trace.
		return
	}
	gp := getg()
	mp := acquirem() // we must not be preempted while accessing profstack
	nstk := 0
	if gp.m.curg == nil || gp.m.curg == gp {
		nstk = callers(skip, mp.profStack)
	}
	saveBlockEventStack(cycles, rate, mp.profStack[:nstk], which)
	releasem(mp)
}

func fpTracebackPartialExpand(skip int, fp unsafe.Pointer, pcBuf []uintptr) int { return 0 }

func (prof *mLockProfile) captureStack() {}

func _LostContendedRuntimeLock() { _LostContendedRuntimeLock() }

func saveg(pc, sp uintptr, gp *g, r *profilerecord.StackRecord, pcbuf []uintptr) {
	throw("saveg")
}

//go:cgo_import_static rt_always_track
//go:linkname casgstatusAlwaysTrack rt_always_track
var casgstatusAlwaysTrack bool // for tests

//go:cgo_import_static rt_mutex_wait_time
//go:linkname totalMutexWaitTime rt_mutex_wait_time
var totalMutexWaitTime atomic.Int64

// totalMutexWaitTimeNanos is the total time goroutines have spent blocked on sync.Mutex. Not the time
// of runtime-internal locks, which is not recorded.
func totalMutexWaitTimeNanos() int64 { return totalMutexWaitTime.Load() }

// goroutineStacks returns the stacks and labels of all goroutines unless there are more than max.
func goroutineStacks(max, depth int) (stacks [][]uintptr, labels []unsafe.Pointer, n int) {
	pcs := make([]uintptr, max*depth+1)
	labels = make([]unsafe.Pointer, max+1)
	stw := stopTheWorld(stwGoroutineProfile)
	n = rt_goroutine_profile(&pcs[0], depth, &labels[0], max)
	startTheWorld(stw)
	if n > max {
		return nil, nil, n
	}
	for i := range n {
		s := pcs[i*depth:][:depth:depth]
		for j, pc := range s {
			if pc == 0 {
				s = s[:j]
				break
			}
		}
		stacks = append(stacks, s)
	}
	return stacks, labels[:n], n
}

//go:linkname pprof_goroutineLeakProfileWithLabels
func pprof_goroutineLeakProfileWithLabels(p []profilerecord.StackRecord, labels []unsafe.Pointer) (n int, ok bool) {
	return 0, true
}

//go:linkname goroutineLeakGC runtime/pprof.runtime_goroutineLeakGC
func goroutineLeakGC() { GC() }

//go:linkname goroutineleakcount runtime/pprof.runtime_goroutineleakcount
func goroutineleakcount() int { return 0 }

//go:linkname pprof_threadCreateInternal
func pprof_threadCreateInternal(p []profilerecord.StackRecord) (n int, ok bool) {
	n = rt_threads()
	if n > len(p) {
		return n, false
	}
	clear(p[:n])
	return n, true
}

//go:linkname pprof_fpunwindExpand
func pprof_fpunwindExpand(dst, src []uintptr) int { return copy(dst, src) }

//go:linkname runtime_pprof_readProfile runtime/pprof.readProfile
func runtime_pprof_readProfile() ([]uint64, []unsafe.Pointer, bool) { return nil, nil, true }
