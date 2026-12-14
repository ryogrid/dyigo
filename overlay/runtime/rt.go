package runtime

import (
	"internal/runtime/atomic"
	"unsafe"
)

// The interface to crates/rt. These functions follow the C calling convention.

//go:linkname rt_alloc rt_alloc
func rt_alloc(size uintptr, noscan bool) unsafe.Pointer

//go:linkname rt_persistentalloc rt_persistentalloc
func rt_persistentalloc(size, align uintptr) unsafe.Pointer

//go:linkname rt_object rt_object
//go:noescape
func rt_object(p unsafe.Pointer) (base, size uintptr)

//go:linkname rt_is_static rt_is_static
//go:noescape
func rt_is_static(p unsafe.Pointer) bool

// rt_crashing has the output of the current goroutine from now on also go to the descriptor
// given to rt_crash_fd.
//
//go:linkname rt_crashing rt_crashing
func rt_crashing()

//go:linkname rt_crash_fd rt_crash_fd
func rt_crash_fd(fd uintptr) (old uintptr)

//go:linkname rt_exit rt_exit
func rt_exit(code int32)

//go:linkname rt_abort rt_abort
func rt_abort()

//go:linkname rt_breakpoint rt_breakpoint
func rt_breakpoint()

//go:linkname rt_write rt_write
//go:noescape
func rt_write(fd uintptr, p unsafe.Pointer, n int32) int32

//go:linkname rt_read rt_read
//go:noescape
func rt_read(fd int32, p unsafe.Pointer, n int32) int32

//go:linkname rt_nanotime rt_nanotime
func rt_nanotime() int64

//go:linkname rt_walltime rt_walltime
func rt_walltime() (sec, nsec int64)

//go:linkname rt_getrandom rt_getrandom
//go:noescape
func rt_getrandom(p unsafe.Pointer, n uintptr) int

//go:linkname rt_numcpu rt_numcpu
func rt_numcpu() int

//go:linkname rt_itabs rt_itabs
func rt_itabs() (p unsafe.Pointer, n int)

//go:linkname rt_typelinks rt_typelinks
func rt_typelinks() (p unsafe.Pointer, n int)

// The scheduler.

//go:linkname rt_check_layout rt_check_layout
func rt_check_layout(offsets *uintptr, n int)

//go:linkname rt_rand_ready rt_rand_ready
func rt_rand_ready()

//go:linkname mcall rt_mcall
func mcall(fn func(*g))

//go:linkname systemstack rt_systemstack
func systemstack(fn func())

//go:linkname rt_gogo rt_gogo
func rt_gogo(gp unsafe.Pointer)

//go:linkname rt_gopark rt_gopark
func rt_gopark(unlockf func(*g, unsafe.Pointer) bool, lock unsafe.Pointer, reason waitReason)

//go:linkname rt_goready rt_goready
func rt_goready(gp *g)

//go:linkname rt_gosched rt_gosched
func rt_gosched()

//go:linkname rt_run_user rt_run_user
func rt_run_user(on bool)

//go:linkname rt_schedtrace_init rt_schedtrace_init
func rt_schedtrace_init(schedtrace, scheddetail *int32)

//go:linkname rt_goroutine_profile rt_goroutine_profile
func rt_goroutine_profile(pcs *uintptr, depth int, labels *unsafe.Pointer, max int) int

//go:linkname rt_goyield rt_goyield
func rt_goyield()

//go:linkname rt_casgstatus rt_casgstatus
func rt_casgstatus(gp *g, oldval, newval uint32)

//go:linkname rt_newproc1 rt_newproc1
func rt_newproc1(fn *funcval, callergp *g, callerpc uintptr, parked bool, waitreason waitReason) *g

//go:linkname rt_runqput rt_runqput
func rt_runqput(gp *g, next bool)

//go:linkname rt_wakep rt_wakep
func rt_wakep()

//go:linkname rt_gdestroy rt_gdestroy
func rt_gdestroy(gp *g)

// rt_go_system starts a goroutine that does not count as one of the program.
//
//go:linkname rt_go_system rt_go_system
func rt_go_system(fn func())

// rt_helper_park waits until sysmon has something to do for this kind of goroutine.
//
//go:linkname rt_helper_park rt_helper_park
func rt_helper_park(which int, reason waitReason)

//go:linkname rt_goexit rt_goexit
func rt_goexit()

//go:linkname rt_yield rt_yield
func rt_yield()

//go:linkname rt_gcount rt_gcount
func rt_gcount() int

//go:linkname rt_threads rt_threads
func rt_threads() int

//go:linkname rt_set_max_threads rt_set_max_threads
func rt_set_max_threads(n int) int

//go:linkname rt_spin rt_spin
func rt_spin(n uint32)

//go:linkname rt_usleep rt_usleep
func rt_usleep(usec uint32)

//go:linkname rt_lock_thread rt_lock_thread
func rt_lock_thread(on bool)

//go:linkname rt_start_template_thread rt_start_template_thread
func rt_start_template_thread()

//go:linkname rt_gomaxprocs rt_gomaxprocs
func rt_gomaxprocs() int

// rt_procresize changes GOMAXPROCS. custom says that the program or its user wants that.
//
//go:linkname rt_procresize rt_procresize
func rt_procresize(n int, custom bool)

//go:linkname rt_custom_gomaxprocs rt_custom_gomaxprocs
func rt_custom_gomaxprocs() bool

//go:linkname rt_can_spin rt_can_spin
func rt_can_spin() bool

//go:linkname rt_exitsyscall rt_exitsyscall
func rt_exitsyscall()

//go:linkname rt_before_exec rt_before_exec
func rt_before_exec()

//go:linkname rt_after_exec rt_after_exec
func rt_after_exec()

//go:linkname rt_lock rt_lock
func rt_lock(l *mutex)

//go:linkname rt_unlock rt_unlock
func rt_unlock(l *mutex)

//go:linkname rt_preempt_again rt_preempt_again
func rt_preempt_again()

//go:linkname rt_wake_net_poller rt_wake_net_poller
func rt_wake_net_poller(when int64)

//go:linkname rt_time_sleep_until rt_time_sleep_until
func rt_time_sleep_until() int64

// Garbage collection.

//go:linkname rt_gc rt_gc
func rt_gc()

// rt_gc_force collects if there has been no collection for a long time.
//
//go:linkname rt_gc_force rt_gc_force
func rt_gc_force()

//go:linkname rt_gc_percent rt_gc_percent
func rt_gc_percent(percent int32) int32

//go:linkname rt_gc_limit rt_gc_limit
func rt_gc_limit(limit uintptr)

//go:linkname rt_gc_release rt_gc_release
func rt_gc_release()

//go:linkname rt_memstats rt_memstats
//go:noescape
func rt_memstats(s *rtMemStats)

//go:linkname rt_special_add rt_special_add
func rt_special_add(p unsafe.Pointer, kind int, payload unsafe.Pointer) bool

//go:linkname rt_special_get rt_special_get
func rt_special_get(p unsafe.Pointer, kind int) unsafe.Pointer

//go:linkname rt_special_remove rt_special_remove
func rt_special_remove(p unsafe.Pointer, kind int, payload unsafe.Pointer) bool

//go:linkname rt_finalizer_next rt_finalizer_next
func rt_finalizer_next() unsafe.Pointer

//go:linkname rt_finalizers_idle rt_finalizers_idle
func rt_finalizers_idle() bool

// Signals.

//go:linkname rt_signal_arrivals rt_signal_arrivals
func rt_signal_arrivals() uint32

//go:linkname rt_signal_poll rt_signal_poll
func rt_signal_poll() uint32

//go:linkname rt_signal_wait rt_signal_wait
func rt_signal_wait(seen uint32)

//go:linkname rt_signal_set rt_signal_set
func rt_signal_set(sig uint32, action int)

//go:linkname rt_signal_idle rt_signal_idle
func rt_signal_idle() bool

//go:linkname rt_sigpipe rt_sigpipe
func rt_sigpipe()

//go:linkname rt_signals_block rt_signals_block
func rt_signals_block(how int)

// cgo.

//go:linkname rt_cgocall rt_cgocall
func rt_cgocall(fn, arg unsafe.Pointer) int32

//go:linkname rt_cgo_init rt_cgo_init
func rt_cgo_init(extraMInUse *atomic.Uint32)

//go:linkname rt_setenv rt_setenv
func rt_setenv(k, v unsafe.Pointer)

//go:linkname rt_is_global rt_is_global
//go:noescape
func rt_is_global(p unsafe.Pointer) bool

//go:linkname rt_object_noscan rt_object_noscan
//go:noescape
func rt_object_noscan(p unsafe.Pointer) bool

// Panics, functions and tracebacks.

//go:linkname rt_panic rt_panic
func rt_panic(typ, data unsafe.Pointer)

//go:linkname rt_current_panic rt_current_panic
func rt_current_panic() *_panic

//go:linkname rt_signal_info rt_signal_info
func rt_signal_info() *signalInfo

//go:linkname rt_callers rt_callers
//go:noescape
func rt_callers(skip int, pcs *uintptr, max int) int

//go:linkname rt_pc_frames rt_pc_frames
func rt_pc_frames(pc uintptr) (p *frameInfo, n int)

//go:linkname rt_traceback_init rt_traceback_init
//go:noescape
func rt_traceback_init(s *tracebackSettings, runningPanicDefers *atomic.Uint32)

//go:linkname rt_traceback rt_traceback
//go:noescape
func rt_traceback(buf *byte, max int, skip int, mode int) int

//go:linkname rt_outer_pc rt_outer_pc
func rt_outer_pc(pc uintptr, depth int) uintptr
