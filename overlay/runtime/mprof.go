package runtime

import (
	"internal/profilerecord"
	"unsafe"
)

// Profiles. Nothing is sampled yet, so all of them are empty except for the
// list of goroutines. Oracle: mprof.go, cpuprof.go.

// MemProfileRate controls the fraction of memory allocations
// that are recorded and reported in the memory profile.
var MemProfileRate int = 512 * 1024

// A StackRecord describes a single execution stack.
type StackRecord struct {
	Stack0 [32]uintptr // stack trace for this record; ends at first 0 entry
}

func stack0(s []uintptr) []uintptr {
	for i, v := range s {
		if v == 0 {
			return s[0:i]
		}
	}
	return s
}

// Stack returns the stack trace associated with the record,
// a prefix of r.Stack0.
func (r *StackRecord) Stack() []uintptr { return stack0(r.Stack0[:]) }

// A MemProfileRecord describes the live objects allocated
// by a particular call sequence (stack trace).
type MemProfileRecord struct {
	AllocBytes, FreeBytes     int64       // number of bytes allocated, freed
	AllocObjects, FreeObjects int64       // number of objects allocated, freed
	Stack0                    [32]uintptr // stack trace for this record; ends at first 0 entry
}

// InUseBytes returns the number of bytes in use (AllocBytes - FreeBytes).
func (r *MemProfileRecord) InUseBytes() int64 { return r.AllocBytes - r.FreeBytes }

// InUseObjects returns the number of objects in use (AllocObjects - FreeObjects).
func (r *MemProfileRecord) InUseObjects() int64 { return r.AllocObjects - r.FreeObjects }

// Stack returns the stack trace associated with the record,
// a prefix of r.Stack0.
func (r *MemProfileRecord) Stack() []uintptr { return stack0(r.Stack0[:]) }

// MemProfile returns a profile of memory allocated and freed per allocation
// site.
func MemProfile(p []MemProfileRecord, inuseZero bool) (n int, ok bool) { return 0, true }

// BlockProfileRecord describes blocking events originated
// at a particular call sequence (stack trace).
type BlockProfileRecord struct {
	Count  int64
	Cycles int64
	StackRecord
}

// BlockProfile returns n, the number of records in the current blocking profile.
func BlockProfile(p []BlockProfileRecord) (n int, ok bool) { return 0, true }

// MutexProfile returns n, the number of records in the current mutex profile.
func MutexProfile(p []BlockProfileRecord) (n int, ok bool) { return 0, true }

// ThreadCreateProfile returns n, the number of records in the thread creation profile.
func ThreadCreateProfile(p []StackRecord) (n int, ok bool) {
	n = rt_threads()
	if n > len(p) {
		return n, false
	}
	clear(p[:n]) // the stacks are not recorded by the oracle either
	return n, true
}

var blockprofilerate, mutexprofilerate uint64 // always 0

func blockevent(cycles int64, skip int) {}
func mutexevent(cycles int64, skip int) {}

// SetBlockProfileRate controls the fraction of goroutine blocking events
// that are reported in the blocking profile.
func SetBlockProfileRate(rate int) {}

var mutexProfileFraction int

// SetMutexProfileFraction controls the fraction of mutex contention events
// that are reported in the mutex profile.
func SetMutexProfileFraction(rate int) int {
	old := mutexProfileFraction
	if rate >= 0 {
		mutexProfileFraction = rate
	}
	return old
}

// SetCPUProfileRate sets the CPU profiling rate to hz samples per second.
func SetCPUProfileRate(hz int) {
	if hz > 0 {
		throw("CPU profiles are not implemented")
	}
}

// CPUProfile panics.
func CPUProfile() []byte { panic("CPUProfile no longer available") }

//go:linkname pprof_memProfileInternal
func pprof_memProfileInternal(p []profilerecord.MemProfileRecord, inuseZero bool) (n int, ok bool) {
	return 0, true
}

//go:linkname pprof_blockProfileInternal
func pprof_blockProfileInternal(p []profilerecord.BlockProfileRecord) (n int, ok bool) {
	return 0, true
}

//go:linkname pprof_mutexProfileInternal
func pprof_mutexProfileInternal(p []profilerecord.BlockProfileRecord) (n int, ok bool) {
	return 0, true
}

//go:linkname pprof_cyclesPerSecond runtime/pprof.runtime_cyclesPerSecond
func pprof_cyclesPerSecond() int64 { return ticksPerSecond() }

//go:linkname pprof_goroutineProfileWithLabels
func pprof_goroutineProfileWithLabels(p []profilerecord.StackRecord, labels []unsafe.Pointer) (n int, ok bool) {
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

// goroutineStacks returns the stacks and labels of all goroutines unless there are more than max.
func goroutineStacks(max, depth int) (stacks [][]uintptr, labels []unsafe.Pointer, n int) {
	pcs := make([]uintptr, max*depth+1)
	labels = make([]unsafe.Pointer, max+1)
	n = rt_goroutine_profile(&pcs[0], depth, &labels[0], max)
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

//go:linkname pprof_makeProfStack
func pprof_makeProfStack() []uintptr { return make([]uintptr, maxProfStackDepth) }

//go:linkname runtime_pprof_readProfile runtime/pprof.readProfile
func runtime_pprof_readProfile() ([]uint64, []unsafe.Pointer, bool) { return nil, nil, true }
