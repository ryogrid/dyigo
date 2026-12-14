package runtime

import "unsafe"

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

// Goroutines.

//go:linkname rt_getg rt_getg
func rt_getg() unsafe.Pointer

//go:linkname rt_setg rt_setg
func rt_setg(gp unsafe.Pointer)

//go:linkname rt_goid rt_goid
func rt_goid() uint64

//go:linkname rt_stack rt_stack
func rt_stack() (lo, hi uintptr)

//go:linkname rt_go_system rt_go_system
func rt_go_system(fn unsafe.Pointer)

// rt_background says that the current goroutine does not keep the program from being
// deadlocked.
//
//go:linkname rt_background rt_background
func rt_background()

//go:linkname rt_goexit rt_goexit
func rt_goexit()

//go:linkname rt_yield rt_yield
func rt_yield()

//go:linkname rt_gcount rt_gcount
func rt_gcount() int

//go:linkname rt_threads rt_threads
func rt_threads() int

//go:linkname rt_spin rt_spin
func rt_spin(n uint32)

//go:linkname rt_usleep rt_usleep
func rt_usleep(usec uint32)

//go:linkname rt_sleep rt_sleep
func rt_sleep(ns int64)

//go:linkname rt_park_forever rt_park_forever
func rt_park_forever()

//go:linkname rt_proc_pin rt_proc_pin
func rt_proc_pin() int

//go:linkname rt_proc_unpin rt_proc_unpin
func rt_proc_unpin()

//go:linkname rt_gomaxprocs rt_gomaxprocs
func rt_gomaxprocs(n int) int

//go:linkname rt_coro_new rt_coro_new
func rt_coro_new(c, fn unsafe.Pointer, pc uintptr)

//go:linkname rt_coro_switch rt_coro_switch
func rt_coro_switch(c unsafe.Pointer) bool

//go:linkname rt_coro_exit rt_coro_exit
func rt_coro_exit(c unsafe.Pointer)

// Synchronisation.

//go:linkname rt_mutex_lock rt_mutex_lock
func rt_mutex_lock(key *uint32)

//go:linkname rt_mutex_unlock rt_mutex_unlock
func rt_mutex_unlock(key *uint32)

//go:linkname rt_semacquire rt_semacquire
func rt_semacquire(addr *uint32, lifo bool, reason uint32)

// rt_semacquire_external is for events from outside of the program.
//
//go:linkname rt_semacquire_external rt_semacquire_external
func rt_semacquire_external(addr *uint32)

// rt_semacquire_idle is for semaphores that only the current bubble uses.
//
//go:linkname rt_semacquire_idle rt_semacquire_idle
func rt_semacquire_idle(addr *uint32)

//go:linkname rt_semrelease rt_semrelease
func rt_semrelease(addr *uint32)

//go:linkname rt_notify_wait rt_notify_wait
func rt_notify_wait(l unsafe.Pointer, t uint32)

//go:linkname rt_notify_all rt_notify_all
func rt_notify_all(l unsafe.Pointer)

//go:linkname rt_notify_one rt_notify_one
func rt_notify_one(l unsafe.Pointer)

// Channels.

//go:linkname rt_makechan rt_makechan
func rt_makechan(elem *_type, n int) unsafe.Pointer

//go:linkname rt_send rt_send
//go:noescape
func rt_send(c, elem unsafe.Pointer)

//go:linkname rt_recv rt_recv
//go:noescape
func rt_recv(c, elem unsafe.Pointer) bool

//go:linkname rt_close rt_close
func rt_close(c unsafe.Pointer)

//go:linkname rt_chanlen rt_chanlen
func rt_chanlen(c unsafe.Pointer) int

//go:linkname rt_chancap rt_chancap
func rt_chancap(c unsafe.Pointer) int

//go:linkname rt_select rt_select
//go:noescape
func rt_select(cases unsafe.Pointer, n int, block bool, ok *bool) int

// Timers.

//go:linkname rt_timer_init rt_timer_init
func rt_timer_init(t *timer, c unsafe.Pointer)

//go:linkname rt_timer_set rt_timer_set
func rt_timer_set(t *timer, when, period int64) bool

//go:linkname rt_timer_modify rt_timer_modify
func rt_timer_modify(t *timer, when, period int64, seq uintptr)

//go:linkname rt_timer_due rt_timer_due
//go:noescape
func rt_timer_due(t *timer, seq *uintptr, delta *int64) bool

//go:linkname rt_timer_next rt_timer_next
//go:noescape
func rt_timer_next(seq *uintptr, delta *int64) *timer

// Garbage collection.

//go:linkname rt_gc rt_gc
func rt_gc()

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

//go:linkname rt_signal_recv rt_signal_recv
func rt_signal_recv() uint32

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
func rt_cgo_init()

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

//go:linkname rt_signal_info rt_signal_info
func rt_signal_info() *signalInfo

//go:linkname rt_lock_thread rt_lock_thread
func rt_lock_thread(n int32)

//go:linkname rt_callers rt_callers
//go:noescape
func rt_callers(skip int, pcs *uintptr, max int) int

//go:linkname rt_pc_frames rt_pc_frames
func rt_pc_frames(pc uintptr) (p *frameInfo, n int)

//go:linkname rt_traceback_init rt_traceback_init
//go:noescape
func rt_traceback_init(s *tracebackSettings)

//go:linkname rt_traceback rt_traceback
//go:noescape
func rt_traceback(buf *byte, max int, skip int, mode int) int

//go:linkname rt_outer_pc rt_outer_pc
func rt_outer_pc(pc uintptr, depth int) uintptr
