package runtime

import (
	"internal/runtime/exithook"
	"internal/runtime/maps"
	"internal/runtime/sys"
	"unsafe"
)

// rtMain is the main goroutine: it does what the oracle's schedinit and main
// do. start runs the initialisation of all packages and main.main.
func rtMain(c int32, v **byte, start func()) {
	args(c, v)
	goargs()
	goenvs_unix()
	parseRuntimeDebugVars(gogetenv("GODEBUG"))
	rt_traceback_init(&settings)
	finishDebugVarsSetup()
	randinit()
	maps.AlgInit()
	itabsinit()
	if invalidGODEBUG.key != "" {
		fatal("invalid GODEBUG setting " + invalidGODEBUG.key + "=" + invalidGODEBUG.value)
	}
	if p := gogetenv("GOGC"); p != "" {
		setGCPercent(readGOGC(p))
	}
	if n, ok := parseByteCount(gogetenv("GOMAXPROCS")); ok && n > 0 {
		rt_gomaxprocs(int(n))
	}
	gcenable()
	exithook.Gosched = Gosched
	exithook.Goid = rt_goid
	exithook.Throw = throw
	if iscgo {
		mainInitDoneChan = make(chan bool)
		rt_cgo_init()
	}
	// Programs may do things in init that only the main thread can do.
	lockOSThread()
	start()
	exithook.Run(0)
	exit(0)
}

// rtGoexit runs the function of a new goroutine. It shows as runtime.goexit.
func rtGoexit(fn func()) { fn() }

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
func Gosched() { rt_yield() }

// Breakpoint executes a breakpoint trap.
func Breakpoint() { breakpoint() }

// LockOSThread wires the calling goroutine to its current operating system thread.
// Every goroutine has a thread of its own, so this only counts, for lockedOSThread
// and tracebacks.
func LockOSThread() {
	getg().m.lockedExt++
	rt_lock_thread(1)
}

// UnlockOSThread undoes an earlier call to LockOSThread.
func UnlockOSThread() {
	if mp := getg().m; mp.lockedExt > 0 {
		mp.lockedExt--
		rt_lock_thread(-1)
	}
}

// The same for the runtime itself.
func lockOSThread() {
	getg().m.lockedInt++
	rt_lock_thread(1)
}

func unlockOSThread() {
	getg().m.lockedInt--
	rt_lock_thread(-1)
}

func lockedOSThread() bool {
	mp := getg().m
	return mp.lockedExt != 0 || mp.lockedInt != 0
}

//go:linkname syscall_runtime_doAllThreadsSyscall syscall.runtime_doAllThreadsSyscall
func syscall_runtime_doAllThreadsSyscall(trap, a1, a2, a3, a4, a5, a6 uintptr) (r1, r2, err uintptr) {
	if iscgo {
		// In cgo, we are not aware of threads created in C, so this approach will not work.
		panic("doAllThreadsSyscall not supported with cgo enabled")
	}
	throw("dyigo does not implement system calls on all threads")
	return
}

// GOMAXPROCS sets the maximum number of CPUs that can be executing
// simultaneously and returns the previous setting. If n < 1, it does not change
// the current setting. The kernel schedules all goroutines, so the number only
// limits how many can be pinned, which is what sync.Pool depends on.
func GOMAXPROCS(n int) int { return rt_gomaxprocs(n) }

// SetDefaultGOMAXPROCS updates the GOMAXPROCS setting to the runtime
// default, ignoring the GOMAXPROCS environment variable.
func SetDefaultGOMAXPROCS() { rt_gomaxprocs(rt_numcpu()) }

func defaultGOMAXPROCSUpdateGODEBUG() {}

// NumCPU returns the number of logical CPUs usable by the current process.
func NumCPU() int { return rt_numcpu() }

// NumGoroutine returns the number of goroutines that currently exist.
func NumGoroutine() int { return rt_gcount() }

var modinfo string

//go:linkname debug_modinfo runtime/debug.modinfo
func debug_modinfo() string { return modinfo }

//go:linkname setMaxThreads runtime/debug.setMaxThreads
func setMaxThreads(in int) (out int) {
	out = maxThreads
	maxThreads = in
	if rt_threads() > in {
		print("runtime: program exceeds ", in, "-thread limit\n")
		throw("thread exhaustion")
	}
	return
}

var maxThreads = 10000

func acquirem() *m {
	gp := getg()
	gp.m.locks++
	return gp.m
}

func releasem(mp *m) { mp.locks-- }

//go:linkname sync_runtime_procPin sync.runtime_procPin
func sync_runtime_procPin() int { return rt_proc_pin() }

//go:linkname sync_runtime_procUnpin sync.runtime_procUnpin
func sync_runtime_procUnpin() { rt_proc_unpin() }

//go:linkname sync_atomic_runtime_procPin sync/atomic.runtime_procPin
func sync_atomic_runtime_procPin() int { return rt_proc_pin() }

//go:linkname sync_atomic_runtime_procUnpin sync/atomic.runtime_procUnpin
func sync_atomic_runtime_procUnpin() { rt_proc_unpin() }

func canSpin(i int) bool { return i < 4 && rt_numcpu() > 1 && rt_gomaxprocs(0) > 1 }

//go:linkname internal_sync_runtime_canSpin internal/sync.runtime_canSpin
func internal_sync_runtime_canSpin(i int) bool { return canSpin(i) }

//go:linkname internal_sync_runtime_doSpin internal/sync.runtime_doSpin
func internal_sync_runtime_doSpin() { rt_spin(30) }

//go:linkname sync_runtime_canSpin sync.runtime_canSpin
func sync_runtime_canSpin(i int) bool { return canSpin(i) }

//go:linkname sync_runtime_doSpin sync.runtime_doSpin
func sync_runtime_doSpin() { rt_spin(30) }

// System calls block only the goroutine that makes them.

//go:linkname entersyscall
func entersyscall() {}

//go:linkname exitsyscall
func exitsyscall() {}

//go:linkname syscall_runtime_BeforeFork syscall.runtime_BeforeFork
func syscall_runtime_BeforeFork() {
	// Signal handlers of this program must not run in the child.
	rt_signals_block(0)
}

//go:linkname syscall_runtime_AfterFork syscall.runtime_AfterFork
func syscall_runtime_AfterFork() { rt_signals_block(1) }

//go:linkname syscall_runtime_AfterForkInChild syscall.runtime_AfterForkInChild
func syscall_runtime_AfterForkInChild() { rt_signals_block(2) }

//go:linkname syscall_runtime_BeforeExec syscall.runtime_BeforeExec
func syscall_runtime_BeforeExec() {}

//go:linkname syscall_runtime_AfterExec syscall.runtime_AfterExec
func syscall_runtime_AfterExec() {}

// coro is the state of a coroutine created by newcoro. Oracle: coro.go.
type coro struct {
	gp unsafe.Pointer // the goroutine to switch to, owned by crates/rt
	f  func(*coro)
}

//go:linkname newcoro

// newcoro creates a new coro containing a
// goroutine blocked waiting to run f
// and returns that coro.
func newcoro(f func(*coro)) *coro {
	c := &coro{f: f}
	start := func() {
		defer rt_coro_exit(unsafe.Pointer(c))
		c.f(c)
	}
	rt_coro_new(unsafe.Pointer(c), *(*unsafe.Pointer)(unsafe.Pointer(&start)), sys.GetCallerPC())
	return c
}

//go:linkname coroswitch

// coroswitch switches to the goroutine blocked on c
// and then blocks the current goroutine on c.
func coroswitch(c *coro) {
	if !rt_coro_switch(unsafe.Pointer(c)) {
		throw("coroswitch on exited coro")
	}
}
