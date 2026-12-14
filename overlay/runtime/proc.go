package runtime

import (
	"internal/runtime/exithook"
	"internal/runtime/maps"
	"internal/strconv"
	"internal/stringslite"
	"unsafe"
)

// What Go code needs of the oracle's proc.go and debug.go. The scheduler is in crates/rt/src/proc.rs.

// rtSchedinit prepares the runtime. It runs on g0 of the first thread, before there are any Ps, and
// returns their number. Oracle: rt0_go, schedinit.
func rtSchedinit(c int32, v **byte) int32 {
	rtLayout()
	// osinit
	args(c, v)
	numCPUStartup = getCPUCount()
	physPageSize = 4096
	physHugePageSize = getHugePageSize()

	// The environment is needed before memory can be allocated for a copy.
	if godebug, ok := getGodebugEarly(); ok {
		parseRuntimeDebugVars(godebug)
	}
	randinit()
	mrandinit(getg().m)
	mallocinit()
	// mheap.grow marks a random part of the first chunk of the heap as used, which can leave a single page. So
	// the first span must be a small one, like that of mcommoninit in the oracle.
	firstObject = new(*m)
	maps.AlgInit()
	modulesinit()
	itabsinit()
	goargs()
	goenvs_unix()
	rt_traceback_init(&settings, &runningPanicDefers)
	finishDebugVarsSetup()
	rt_schedtrace_init(&debug.schedtrace, &debug.scheddetail)
	gcinit()
	gcstressinit()
	rt_rand_ready() // from now on, Ms call rtMinit
	if disableMemoryProfiling {
		// If disableMemoryProfiling is set, update MemProfileRate
		// to 0 to turn off memprofile for the remainder
		// of the program run.
		MemProfileRate = 0
	}
	defaultGOMAXPROCSInit()
	if n, err := strconv.ParseInt(gogetenv("GOMAXPROCS"), 10, 32); err == nil && n > 0 {
		rt_set_custom_gomaxprocs(true)
		return int32(n)
	}
	return defaultGOMAXPROCS(numCPUStartup)
}

var firstObject **m

//go:linkname rt_set_custom_gomaxprocs rt_set_custom_gomaxprocs
func rt_set_custom_gomaxprocs(custom bool)

func getHugePageSize() uintptr {
	var numbuf [20]byte
	const sysTHPSizePath = "/sys/kernel/mm/transparent_hugepage/hpage_pmd_size\x00"
	fd := open(unsafe.StringData(sysTHPSizePath), 0 /* O_RDONLY */, 0)
	if fd < 0 {
		return 0
	}
	ptr := noescape(unsafe.Pointer(&numbuf[0]))
	n := read(fd, ptr, int32(len(numbuf)))
	closefd(fd)
	if n <= 0 {
		return 0
	}
	n-- // remove trailing newline
	v, err := strconv.ParseInt(slicebytetostringtmp((*byte)(ptr), int(n)), 10, 64)
	if err != nil || v < 0 {
		v = 0
	}
	if v&(v-1) != 0 {
		// v is not a power of 2
		return 0
	}
	return uintptr(v)
}

// getGodebugEarly extracts the environment variable GODEBUG from the environment on
// Unix-like operating systems and returns it. This function exists to extract GODEBUG
// early before much of the runtime is initialized.
//
// Returns nil, false if OS doesn't provide env vars early in the init sequence.
func getGodebugEarly() (string, bool) {
	const prefix = "GODEBUG="
	var env string
	switch GOOS {
	case "aix", "darwin", "ios", "dragonfly", "freebsd", "netbsd", "openbsd", "illumos", "solaris", "linux":
		// Similar to goenv_unix but extracts the environment value for
		// GODEBUG directly.
		// TODO(moehrmann): remove when general goenvs() can be called before cpuinit()
		n := int32(0)
		for argv_index(argv, argc+1+n) != nil {
			n++
		}

		for i := int32(0); i < n; i++ {
			p := argv_index(argv, argc+1+i)
			s := unsafe.String(p, findnull(p))

			if stringslite.HasPrefix(s, prefix) {
				env = gostringnocopy(p)[len(prefix):]
				break
			}
		}
		break

	default:
		return "", false
	}
	return env, true
}

func mProfStackInit(mp *m) {
	if debug.profstackdepth == 0 {
		// debug.profstack is set to 0 by the user, or we're being called from
		// schedinit before parsedebugvars.
		return
	}
	mp.profStack = makeProfStackFP()
	mp.mLockProfile.stack = makeProfStackFP()
}

// makeProfStackFP creates a buffer large enough to hold a maximum-sized stack
// trace as well as any additional frames needed for frame pointer unwinding
// with delayed inline expansion.
func makeProfStackFP() []uintptr {
	// The "1" term is to account for the first stack entry being
	// taken up by a "skip" sentinel value for profilers which
	// defer inline frame expansion until the profile is reported.
	// The "maxSkip" term is for frame pointer unwinding, where we
	// want to end up with debug.profstackdebth frames but will discard
	// some "physical" frames to account for skipping.
	return make([]uintptr, 1+maxSkip+debug.profstackdepth)
}

// makeProfStack returns a buffer large enough to hold a maximum-sized stack
// trace.
func makeProfStack() []uintptr { return make([]uintptr, debug.profstackdepth) }

//go:linkname pprof_makeProfStack
func pprof_makeProfStack() []uintptr { return makeProfStack() }

// runtimeInitTime is the nanotime() at which the runtime started.
var runtimeInitTime int64

// rtMain is the main goroutine: it does what the oracle's main does. start runs the initialisation
// of all packages and main.main.
func rtMain(start func()) {
	// Lock the main goroutine onto this, the process's main OS thread, during initialization.
	// Programs may do things in init that only the main thread can do.
	lockOSThread()
	// Record when the world started.
	// Must be before doInit for tracing init.
	runtimeInitTime = nanotime()
	if k := invalidGODEBUG.key; k != "" {
		v := invalidGODEBUG.value
		r := strconv.Itoa(invalidGODEBUG.removed)
		fatal(`removed GODEBUG "` + k + `" set to old value "` + v + `" in environment (https://go.dev/doc/godebug#go-1` + r + `)`)
	}
	gcenable()
	goSystem(forcegchelper)
	exithook.Gosched = Gosched
	exithook.Goid = func() uint64 { return getg().goid }
	exithook.Throw = throw
	defaultGOMAXPROCSUpdateEnable()
	if iscgo {
		mainInitDoneChan = make(chan bool)
		// For threads created by locked goroutines.
		rt_start_template_thread()
		rt_cgo_init(&extraMInUse)
	}
	defer func() {
		if !initDone {
			unlockOSThread() // for runtime.Goexit in an init function
		}
	}()
	start()

	// Make racy client program work: if panicking on
	// another goroutine at the same time as main returns,
	// let the other goroutine finish printing the panic trace.
	// Once it does, it will exit. See issues 3934 and 20018.
	if runningPanicDefers.Load() != 0 {
		// Running deferred functions should not take long.
		for c := 0; c < 1000; c++ {
			if runningPanicDefers.Load() == 0 {
				break
			}
			Gosched()
		}
	}
	if panicking.Load() != 0 {
		gopark(nil, nil, waitReasonPanicWait, traceBlockForever, 1)
	}
	exithook.Run(0)
	exit(0)
}

// initDone is set when the main goroutine is no longer locked to the main thread.
var initDone bool

// rtGoexit runs the function of a new goroutine. It shows as runtime.goexit.
func rtGoexit(fn func()) { fn() }

// For crates/rt, which cannot block goroutines other than by its own means.
func rtSemacquire(addr *uint32) { semacquire(addr) }
func rtSemrelease(addr *uint32) { semrelease1(addr, true, 0) }

func rtCheckTimers(ts *timers, now int64, pollUntil *int64, ran *uint64) int64 {
	rnow, until, r := ts.check(now, nil)
	*pollUntil = until
	if r {
		*ran = 1
	}
	return rnow
}

// rtTakeTimers moves the timers of a P that is no longer used.
func rtTakeTimers(to, from *timers) { to.take(from) }

func rtBubbleStatus(bubble *synctestBubble, gp *g, oldval, newval uint32) {
	bubble.changegstatus(gp, oldval, newval)
}

func rtBubbleActive(bubble *synctestBubble, delta int) {
	if delta > 0 {
		bubble.incActive()
	} else {
		bubble.decActive()
	}
}

func sysargs(argc int32, argv **byte) {
	// The auxiliary vector follows the environment.
	n := argc + 1
	for argv_index(argv, n) != nil {
		n++
	}
	p := (*[1 << 20]uintptr)(add(unsafe.Pointer(argv), uintptr(n+1)*8))
	i := 0
	for p[i] != 0 {
		i += 2
	}
	auxv = p[:i:i]
}

func readRandom(r []byte) int {
	return rt_getrandom(unsafe.Pointer(&r[0]), uintptr(len(r)))
}

//go:linkname os_beforeExit os.runtime_beforeExit
func os_beforeExit(exitCode int) {
	exithook.Run(exitCode)
}

// Gosched yields the processor, allowing other goroutines to run. It does not
// suspend the current goroutine, so execution resumes automatically.
func Gosched() { rt_gosched() }

func goyield() { rt_goyield() }

// gopark puts the current goroutine into a waiting state and calls unlockf on the
// system stack.
//
// If unlockf returns false, the goroutine is resumed.
//
// Reason explains why the goroutine has been parked. It is displayed in stack
// traces and heap dumps.
//
//go:linkname gopark
func gopark(unlockf func(*g, unsafe.Pointer) bool, lock unsafe.Pointer, reason waitReason, traceReason traceBlockReason, traceskip int) {
	rt_gopark(unlockf, lock, reason)
}

func goready(gp *g, traceskip int) { rt_goready(gp) }

func casgstatus(gp *g, oldval, newval uint32) { rt_casgstatus(gp, oldval, newval) }

func newproc1(fn *funcval, callergp *g, callerpc uintptr, parked bool, waitreason waitReason) *g {
	return rt_newproc1(fn, callergp, callerpc, parked, waitreason)
}

func runqput(pp *p, gp *g, next bool) { rt_runqput(gp, next) }
func wakep()                          { rt_wakep() }
func wakeNetPoller(when int64)        { rt_wake_net_poller(when) }
func timeSleepUntil() int64           { return rt_time_sleep_until() }
func gdestroy(gp *g)                  { rt_gdestroy(gp) }

func gogo(buf *gobuf) { rt_gogo(unsafe.Pointer(uintptr(unsafe.Pointer(buf)) - unsafe.Offsetof(g{}.sched))) }

// Breakpoint executes a breakpoint trap.
func Breakpoint() { breakpoint() }

// GOMAXPROCS sets the maximum number of CPUs that can be executing
// simultaneously and returns the previous setting. If n < 1, it does not change
// the current setting. See the oracle's debug.go for the default.
func GOMAXPROCS(n int) int {
	ret := rt_gomaxprocs()
	if n > 0 {
		procresize(n, true)
	}
	return ret
}

// procresize changes GOMAXPROCS. custom says that the program or its user wants that.
func procresize(n int, custom bool) {
	stw := stopTheWorldGC(stwGOMAXPROCS)
	// newprocs will be processed by startTheWorld
	rt_set_newprocs(n, custom)
	startTheWorldGC(stw)
}

//go:linkname rt_set_newprocs rt_set_newprocs
func rt_set_newprocs(n int, custom bool)

// SetDefaultGOMAXPROCS updates the GOMAXPROCS setting to the runtime
// default, as described by [GOMAXPROCS], ignoring the GOMAXPROCS
// environment variable.
func SetDefaultGOMAXPROCS() {
	if procs := int(defaultGOMAXPROCS(0)); rt_custom_gomaxprocs() || procs != rt_gomaxprocs() {
		procresize(procs, false)
	}
}

func getCPUCount() int32 { return int32(rt_numcpu()) }

var updatemaxprocs = &godebugInc{name: "updatemaxprocs"}

// Goroutines that sysmon wakes, see rt_helper_park.
const (
	helperForceGC = iota
	helperMaxProcs
)

func defaultGOMAXPROCSUpdateEnable() {
	if debug.updatemaxprocs == 0 {
		updatemaxprocs.IncNonDefault()
		return
	}
	goSystem(updateMaxProcsGoroutine)
}

func updateMaxProcsGoroutine() {
	for {
		rt_helper_park(helperMaxProcs, waitReasonUpdateGOMAXPROCSIdle)
		if rt_custom_gomaxprocs() {
			return
		}
		if procs := int(defaultGOMAXPROCS(0)); procs != rt_gomaxprocs() {
			procresize(procs, false)
		}
	}
}

func forcegchelper() {
	for {
		rt_helper_park(helperForceGC, waitReasonForceGCIdle)
		if debug.gctrace > 0 {
			println("GC forced")
		}
		// Time-triggered, fully concurrent.
		gcStart(gcTrigger{kind: gcTriggerTime, now: nanotime()})
	}
}

func goSystem(fn func()) { rt_go_system(fn) }

// NumCPU returns the number of logical CPUs usable by the current process.
func NumCPU() int { return int(numCPUStartup) }

// NumGoroutine returns the number of goroutines that currently exist.
func NumGoroutine() int { return rt_gcount(false) }

var modinfo string

//go:linkname debug_modinfo runtime/debug.modinfo
func debug_modinfo() string { return modinfo }

//go:linkname setMaxThreads runtime/debug.setMaxThreads
func setMaxThreads(in int) (out int) { return rt_set_max_threads(in) }

func releasem(mp *m) {
	gp := getg()
	mp.locks--
	if mp.locks == 0 && gp.preempt {
		// restore the preemption request in case we've cleared it in newstack
		rt_preempt_again()
	}
}

func lock(l *mutex)    { rt_lock(l) }
func unlock(l *mutex)  { rt_unlock(l) }
func lock2(l *mutex)   { rt_lock(l) }
func unlock2(l *mutex) { rt_unlock(l) }

const mutexMLocksDelta = 1

// getm is for tests of cgo.
func getm() uintptr { return uintptr(unsafe.Pointer(getg().m)) }

func lockedOSThread() bool {
	gp := getg()
	return gp.lockedm != 0 && gp.m.lockedg != 0
}

// dolockOSThread is called by LockOSThread and lockOSThread below
// after they modify m.locked.
func dolockOSThread() { rt_lock_thread(true) }

// LockOSThread wires the calling goroutine to its current operating system thread.
// The calling goroutine will always execute in that thread,
// and no other goroutine will execute in it,
// until the calling goroutine has made as many calls to
// [UnlockOSThread] as to LockOSThread.
// If the calling goroutine exits without unlocking the thread,
// the thread will be terminated.
//
// All init functions are run on the startup thread. Calling LockOSThread
// from an init function will cause the main function to be invoked on
// that thread.
//
// A goroutine should call LockOSThread before calling OS services or
// non-Go library functions that depend on per-thread state.
func LockOSThread() {
	// If we need to start a new thread from the locked
	// thread, we need the template thread. Start it now
	// while we're in a known-good state.
	rt_start_template_thread()
	mp := getg().m
	mp.lockedExt++
	if mp.lockedExt == 0 {
		mp.lockedExt--
		panic("LockOSThread nesting overflow")
	}
	dolockOSThread()
}

func lockOSThread() {
	getg().m.lockedInt++
	dolockOSThread()
}

func dounlockOSThread() {
	if mp := getg().m; mp.lockedInt != 0 || mp.lockedExt != 0 {
		return
	}
	rt_lock_thread(false)
}

// UnlockOSThread undoes an earlier call to LockOSThread.
// If this drops the number of active LockOSThread calls on the
// calling goroutine to zero, it unwires the calling goroutine from
// its fixed operating system thread.
// If there are no active LockOSThread calls, this is a no-op.
func UnlockOSThread() {
	mp := getg().m
	if mp.lockedExt == 0 {
		return
	}
	mp.lockedExt--
	dounlockOSThread()
}

func unlockOSThread() {
	mp := getg().m
	if mp.lockedInt == 0 {
		throw("runtime: internal error: misuse of lockOSThread/unlockOSThread")
	}
	mp.lockedInt--
	dounlockOSThread()
}

func goparkunlock(lock *mutex, reason waitReason, traceReason traceBlockReason, traceskip int) {
	gopark(parkunlock_c, unsafe.Pointer(lock), reason, traceReason, traceskip)
}

func parkunlock_c(gp *g, lock unsafe.Pointer) bool {
	unlock((*mutex)(lock))
	return true
}

func acquireSudog() *sudog {
	// Delicate dance: the semaphore implementation calls
	// acquireSudog, acquireSudog calls new(sudog),
	// new calls malloc, malloc can call the garbage collector,
	// and the garbage collector calls the semaphore implementation
	// in stopTheWorld.
	// Break the cycle by doing acquirem/releasem around new(sudog).
	// The acquirem/releasem increments m.locks during new(sudog),
	// which keeps the garbage collector from being invoked.
	mp := acquirem()
	pp := mp.p.ptr()
	if len(pp.sudogcache) == 0 {
		lock(&sudogs.lock)
		// First, try to grab a batch from central cache.
		for len(pp.sudogcache) < cap(pp.sudogcache)/2 && sudogs.cache != nil {
			s := sudogs.cache
			sudogs.cache = s.next
			s.next = nil
			pp.sudogcache = append(pp.sudogcache, s)
		}
		unlock(&sudogs.lock)
		// If the central cache is empty, allocate a new one.
		if len(pp.sudogcache) == 0 {
			pp.sudogcache = append(pp.sudogcache, new(sudog))
		}
	}
	n := len(pp.sudogcache)
	s := pp.sudogcache[n-1]
	pp.sudogcache[n-1] = nil
	pp.sudogcache = pp.sudogcache[:n-1]
	if s.elem.get() != nil {
		throw("acquireSudog: found s.elem != nil in cache")
	}
	releasem(mp)
	return s
}

func releaseSudog(s *sudog) {
	if s.elem.get() != nil {
		throw("runtime: sudog with non-nil elem")
	}
	if s.isSelect {
		throw("runtime: sudog with non-false isSelect")
	}
	if s.next != nil {
		throw("runtime: sudog with non-nil next")
	}
	if s.prev != nil {
		throw("runtime: sudog with non-nil prev")
	}
	if s.waitlink != nil {
		throw("runtime: sudog with non-nil waitlink")
	}
	if s.c.get() != nil {
		throw("runtime: sudog with non-nil c")
	}
	gp := getg()
	if gp.param != nil {
		throw("runtime: releaseSudog with non-nil gp.param")
	}
	mp := acquirem() // avoid rescheduling to another P
	pp := mp.p.ptr()
	if len(pp.sudogcache) == cap(pp.sudogcache) {
		// Transfer half of local cache to the central cache.
		var first, last *sudog
		for len(pp.sudogcache) > cap(pp.sudogcache)/2 {
			n := len(pp.sudogcache)
			p := pp.sudogcache[n-1]
			pp.sudogcache[n-1] = nil
			pp.sudogcache = pp.sudogcache[:n-1]
			if first == nil {
				first = p
			} else {
				last.next = p
			}
			last = p
		}
		lock(&sudogs.lock)
		last.next = sudogs.cache
		sudogs.cache = first
		unlock(&sudogs.lock)
	}
	pp.sudogcache = append(pp.sudogcache, s)
	releasem(mp)
}

// procPin keeps the current goroutine on its P until procUnpin.
//
//go:linkname procPin
//go:nosplit
func procPin() int {
	mp := getg().m
	mp.locks++
	return int(mp.p.ptr().id)
}

//go:linkname procUnpin
//go:nosplit
func procUnpin() { releasem(getg().m) }

//go:linkname sync_runtime_procPin sync.runtime_procPin
//go:nosplit
func sync_runtime_procPin() int { return procPin() }

//go:linkname sync_runtime_procUnpin sync.runtime_procUnpin
//go:nosplit
func sync_runtime_procUnpin() { procUnpin() }

//go:linkname sync_atomic_runtime_procPin sync/atomic.runtime_procPin
//go:nosplit
func sync_atomic_runtime_procPin() int { return procPin() }

//go:linkname sync_atomic_runtime_procUnpin sync/atomic.runtime_procUnpin
//go:nosplit
func sync_atomic_runtime_procUnpin() { procUnpin() }

const (
	active_spin     = 4
	active_spin_cnt = 30
)

//go:linkname internal_sync_runtime_canSpin internal/sync.runtime_canSpin
func internal_sync_runtime_canSpin(i int) bool {
	return i < active_spin && numCPUStartup > 1 && rt_can_spin()
}

//go:linkname internal_sync_runtime_doSpin internal/sync.runtime_doSpin
func internal_sync_runtime_doSpin() { rt_spin(active_spin_cnt) }

//go:linkname sync_runtime_canSpin sync.runtime_canSpin
func sync_runtime_canSpin(i int) bool { return internal_sync_runtime_canSpin(i) }

//go:linkname sync_runtime_doSpin sync.runtime_doSpin
func sync_runtime_doSpin() { internal_sync_runtime_doSpin() }

// These are in crates/emit/src/intrinsics.ll, as they note the frame of their caller.

//go:linkname entersyscall
func entersyscall()
func entersyscallblock()

//go:linkname exitsyscall
func exitsyscall() { rt_exitsyscall() }

//go:linkname syscall_runtime_BeforeFork syscall.runtime_BeforeFork
func syscall_runtime_BeforeFork() {
	// The child has only this thread, so it must not change Ms.
	getg().m.locks++
	// Signal handlers of this program must not run in the child.
	rt_signals_block(0)
}

//go:linkname syscall_runtime_AfterFork syscall.runtime_AfterFork
func syscall_runtime_AfterFork() {
	rt_signals_block(1)
	releasem(getg().m)
}

//go:linkname syscall_runtime_AfterForkInChild syscall.runtime_AfterForkInChild
func syscall_runtime_AfterForkInChild() { rt_signals_block(2) }

// Threads must not be created during exec: it would fail in the kernel.

//go:linkname syscall_runtime_BeforeExec syscall.runtime_BeforeExec
func syscall_runtime_BeforeExec() { rt_before_exec() }

//go:linkname syscall_runtime_AfterExec syscall.runtime_AfterExec
func syscall_runtime_AfterExec() { rt_after_exec() }

