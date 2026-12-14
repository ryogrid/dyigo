package runtime

import (
	"internal/runtime/atomic"
	"unsafe"
)

// Parts of the oracle's proc.go that the allocator and the collector use: copies of it, except for
// the functions at the end, which call crates/rt.

type stwReason uint8

// Reasons to stop-the-world.
//
// Avoid reusing reasons and add new ones instead.
const (
	stwUnknown                     stwReason = iota // "unknown"
	stwGCMarkTerm                                   // "GC mark termination"
	stwGCSweepTerm                                  // "GC sweep termination"
	stwWriteHeapDump                                // "write heap dump"
	stwGoroutineProfile                             // "goroutine profile"
	stwGoroutineProfileCleanup                      // "goroutine profile cleanup"
	stwAllGoroutinesStack                           // "all goroutines stack trace"
	stwReadMemStats                                 // "read mem stats"
	stwAllThreadsSyscall                            // "AllThreadsSyscall"
	stwGOMAXPROCS                                   // "GOMAXPROCS"
	stwStartTrace                                   // "start trace"
	stwStopTrace                                    // "stop trace"
	stwForTestCountPagesInUse                       // "CountPagesInUse (test)"
	stwForTestReadMetricsSlow                       // "ReadMetricsSlow (test)"
	stwForTestReadMemStatsSlow                      // "ReadMemStatsSlow (test)"
	stwForTestPageCachePagesLeaked                  // "PageCachePagesLeaked (test)"
	stwForTestResetDebugLog                         // "ResetDebugLog (test)"
)

func (r stwReason) String() string {
	return stwReasonStrings[r]
}

func (r stwReason) isGC() bool {
	return r == stwGCMarkTerm || r == stwGCSweepTerm
}

// If you add to this list, also add it to src/internal/trace/parser.go.
// If you change the values of any of the stw* constants, bump the trace
// version number and make a copy of this.
var stwReasonStrings = [...]string{
	stwUnknown:                     "unknown",
	stwGCMarkTerm:                  "GC mark termination",
	stwGCSweepTerm:                 "GC sweep termination",
	stwWriteHeapDump:               "write heap dump",
	stwGoroutineProfile:            "goroutine profile",
	stwGoroutineProfileCleanup:     "goroutine profile cleanup",
	stwAllGoroutinesStack:          "all goroutines stack trace",
	stwReadMemStats:                "read mem stats",
	stwAllThreadsSyscall:           "AllThreadsSyscall",
	stwGOMAXPROCS:                  "GOMAXPROCS",
	stwStartTrace:                  "start trace",
	stwStopTrace:                   "stop trace",
	stwForTestCountPagesInUse:      "CountPagesInUse (test)",
	stwForTestReadMetricsSlow:      "ReadMetricsSlow (test)",
	stwForTestReadMemStatsSlow:     "ReadMemStatsSlow (test)",
	stwForTestPageCachePagesLeaked: "PageCachePagesLeaked (test)",
	stwForTestResetDebugLog:        "ResetDebugLog (test)",
}

// worldStop provides context from the stop-the-world required by the
// start-the-world.
type worldStop struct {
	reason           stwReason
	startedStopping  int64
	finishedStopping int64
	stoppingCPUTime  int64
}

// stopTheWorld stops all P's from executing goroutines, interrupting
// all goroutines at GC safe points and records reason as the reason
// for the stop. On return, only the current goroutine's P is running.
// stopTheWorld must not be called from a system stack and the caller
// must not hold worldsema. The caller must call startTheWorld when
// other P's should resume execution.
//
// stopTheWorld is safe for multiple goroutines to call at the
// same time. Each will execute its own stop, and the stops will
// be serialized.
//
// This is also used by routines that do stack dumps. If the system is
// in panic or being exited, this may not reliably stop all
// goroutines.
//
// Returns the STW context. When starting the world, this context must be
// passed to startTheWorld.
func stopTheWorld(reason stwReason) worldStop {
	semacquire(&worldsema)
	gp := getg()
	gp.m.preemptoff = reason.String()
	systemstack(func() {
		stopTheWorldContext = stopTheWorldWithSema(reason) // avoid write to stack
	})
	return stopTheWorldContext
}

// startTheWorld undoes the effects of stopTheWorld.
//
// w must be the worldStop returned by stopTheWorld.
func startTheWorld(w worldStop) {
	systemstack(func() { startTheWorldWithSema(0, w) })

	// worldsema must be held over startTheWorldWithSema to ensure
	// gomaxprocs cannot change while worldsema is held.
	//
	// Release worldsema with direct handoff to the next waiter, but
	// acquirem so that semrelease1 doesn't try to yield our time.
	//
	// Otherwise if e.g. ReadMemStats is being called in a loop,
	// it might stomp on other attempts to stop the world, such as
	// for starting or ending GC. The operation this blocks is
	// so heavy-weight that we should just try to be as fair as
	// possible here.
	//
	// We don't want to just allow us to get preempted between now
	// and releasing the semaphore because then we keep everyone
	// (including, for example, GCs) waiting longer.
	mp := acquirem()
	mp.preemptoff = ""
	semrelease1(&worldsema, true, 0)
	releasem(mp)
}

// stopTheWorldGC has the same effect as stopTheWorld, but blocks
// until the GC is not running. It also blocks a GC from starting
// until startTheWorldGC is called.
func stopTheWorldGC(reason stwReason) worldStop {
	semacquire(&gcsema)
	return stopTheWorld(reason)
}

// startTheWorldGC undoes the effects of stopTheWorldGC.
//
// w must be the worldStop returned by stopTheWorld.
func startTheWorldGC(w worldStop) {
	startTheWorld(w)
	semrelease(&gcsema)
}

// empty reports whether q is empty.
func (q *gQueue) empty() bool {
	return q.head == 0
}

// push adds gp to the head of q.
func (q *gQueue) push(gp *g) {
	gp.schedlink = q.head
	q.head.set(gp)
	if q.tail == 0 {
		q.tail.set(gp)
	}
	q.size++
}

// pushBack adds gp to the tail of q.
func (q *gQueue) pushBack(gp *g) {
	gp.schedlink = 0
	if q.tail != 0 {
		q.tail.ptr().schedlink.set(gp)
	} else {
		q.head.set(gp)
	}
	q.tail.set(gp)
	q.size++
}

// pushBackAll adds all Gs in q2 to the tail of q. After this q2 must
// not be used.
func (q *gQueue) pushBackAll(q2 gQueue) {
	if q2.tail == 0 {
		return
	}
	q2.tail.ptr().schedlink = 0
	if q.tail != 0 {
		q.tail.ptr().schedlink = q2.head
	} else {
		q.head = q2.head
	}
	q.tail = q2.tail
	q.size += q2.size
}

// pop removes and returns the head of queue q. It returns nil if
// q is empty.
func (q *gQueue) pop() *g {
	gp := q.head.ptr()
	if gp != nil {
		q.head = gp.schedlink
		if q.head == 0 {
			q.tail = 0
		}
		q.size--
	}
	return gp
}

// popList takes all Gs in q and returns them as a gList.
func (q *gQueue) popList() gList {
	stack := gList{q.head, q.size}
	*q = gQueue{}
	return stack
}

// empty reports whether l is empty.
func (l *gList) empty() bool {
	return l.head == 0
}

// push adds gp to the head of l.
func (l *gList) push(gp *g) {
	gp.schedlink = l.head
	l.head.set(gp)
	l.size++
}

// pushAll prepends all Gs in q to l. After this q must not be used.
func (l *gList) pushAll(q gQueue) {
	if !q.empty() {
		q.tail.ptr().schedlink = l.head
		l.head = q.head
		l.size += q.size
	}
}

// pop removes and returns the head of l. If l is empty, it returns nil.
func (l *gList) pop() *g {
	gp := l.head.ptr()
	if gp != nil {
		l.head = gp.schedlink
		l.size--
	}
	return gp
}

// casGToWaiting transitions gp from old to _Gwaiting, and sets the wait reason.
//
// Use this over casgstatus when possible to ensure that a waitreason is set.
func casGToWaiting(gp *g, old uint32, reason waitReason) {
	// Set the wait reason before calling casgstatus, because casgstatus will use it.
	gp.waitreason = reason
	casgstatus(gp, old, _Gwaiting)
}

// casGToWaitingForSuspendG transitions gp from old to _Gwaiting, and sets the wait reason.
// The wait reason must be a valid isWaitingForSuspendG wait reason.
//
// While a goroutine is in this state, it's stack is effectively pinned.
// The garbage collector must not shrink or otherwise mutate the goroutine's stack.
//
// Use this over casgstatus when possible to ensure that a waitreason is set.
func casGToWaitingForSuspendG(gp *g, old uint32, reason waitReason) {
	if !reason.isWaitingForSuspendG() {
		throw("casGToWaitingForSuspendG with non-isWaitingForSuspendG wait reason")
	}
	casGToWaiting(gp, old, reason)
}

// casGFromPreempted attempts to transition gp from _Gpreempted to
// _Gwaiting. If successful, the caller is responsible for
// re-scheduling gp.
func casGFromPreempted(gp *g, old, new uint32) bool {
	if old != _Gpreempted || new != _Gwaiting {
		throw("bad g transition")
	}
	gp.waitreason = waitReasonPreempted
	if !gp.atomicstatus.CompareAndSwap(_Gpreempted, _Gwaiting) {
		return false
	}
	if bubble := gp.bubble; bubble != nil {
		bubble.changegstatus(gp, _Gpreempted, _Gwaiting)
	}
	return true
}

// read returns true if P id's bit is set.
func (p pMask) read(id uint32) bool {
	word := id / 32
	mask := uint32(1) << (id % 32)
	return (atomic.Load(&p[word]) & mask) != 0
}

// set sets P id's bit.
func (p pMask) set(id int32) {
	word := id / 32
	mask := uint32(1) << (id % 32)
	atomic.Or(&p[word], mask)
}

// clear clears P id's bit.
func (p pMask) clear(id int32) {
	word := id / 32
	mask := uint32(1) << (id % 32)
	atomic.And(&p[word], ^mask)
}

// any returns true if any bit in p is set.
func (p pMask) any() bool {
	for i := range p {
		if atomic.Load(&p[i]) != 0 {
			return true
		}
	}
	return false
}

// resize resizes the pMask and returns a new one.
//
// The result may alias p, so callers are encouraged to
// discard p. Not safe for concurrent use.
func (p pMask) resize(nprocs int32) pMask {
	maskWords := (nprocs + 31) / 32

	if maskWords <= int32(cap(p)) {
		return p[:maskWords]
	}
	newMask := make([]uint32, maskWords)
	// No need to copy beyond len, old Ps are irrelevant.
	copy(newMask, p)
	return newMask
}

// All reads and writes of g's status go through readgstatus, casgstatus
// castogscanstatus, casfrom_Gscanstatus.
//
//go:nosplit
func readgstatus(gp *g) uint32 {
	return gp.atomicstatus.Load()
}

// This will return false if the gp is not in the expected status and the cas fails.
// This acts like a lock acquire while the casfromgstatus acts like a lock release.
func castogscanstatus(gp *g, oldval, newval uint32) bool {
	switch oldval {
	case _Grunnable,
		_Grunning,
		_Gwaiting,
		_Gleaked,
		_Gsyscall,
		_Gdeadextra:
		if newval == oldval|_Gscan {
			r := gp.atomicstatus.CompareAndSwap(oldval, newval)
			if r {
				acquireLockRankAndM(lockRankGscan)
			}
			return r

		}
	}
	print("runtime: castogscanstatus oldval=", hex(oldval), " newval=", hex(newval), "\n")
	throw("bad oldval passed to castogscanstatus")
	return false
}

// The Gscanstatuses are acting like locks and this releases them.
// If it proves to be a performance hit we should be able to make these
// simple atomic stores but for now we are going to throw if
// we see an inconsistent state.
func casfrom_Gscanstatus(gp *g, oldval, newval uint32) {
	success := false

	// Check that transition is valid.
	switch oldval {
	default:
		print("runtime: casfrom_Gscanstatus bad oldval gp=", gp, ", oldval=", hex(oldval), ", newval=", hex(newval), "\n")
		dumpgstatus(gp)
		throw("casfrom_Gscanstatus:top gp->status is not in scan state")
	case _Gscanrunnable,
		_Gscanwaiting,
		_Gscanrunning,
		_Gscansyscall,
		_Gscanleaked,
		_Gscanpreempted,
		_Gscandeadextra:
		if newval == oldval&^_Gscan {
			success = gp.atomicstatus.CompareAndSwap(oldval, newval)
		}
	}
	if !success {
		print("runtime: casfrom_Gscanstatus failed gp=", gp, ", oldval=", hex(oldval), ", newval=", hex(newval), "\n")
		dumpgstatus(gp)
		throw("casfrom_Gscanstatus: gp->status is not in scan state")
	}
	releaseLockRankAndM(lockRankGscan)
}

// allGsSnapshot returns a snapshot of the slice of all Gs.
//
// The world must be stopped or allglock must be held.
func allGsSnapshot() []*g {
	assertWorldStoppedOrLockHeld(&allglock)

	// Because the world is stopped or allglock is held, allgadd
	// cannot happen concurrently with this. allgs grows
	// monotonically and existing entries never change, so we can
	// simply return a copy of the slice header. For added safety,
	// we trim everything past len because that can still change.
	return allgs[:len(allgs):len(allgs)]
}

// forEachG calls fn on every G from allgs.
//
// forEachG takes a lock to exclude concurrent addition of new Gs.
func forEachG(fn func(gp *g)) {
	lock(&allglock)
	for _, gp := range allgs {
		fn(gp)
	}
	unlock(&allglock)
}

// forEachGRace calls fn on every G from allgs.
//
// forEachGRace avoids locking, but does not exclude addition of new Gs during
// execution, which may be missed.
func forEachGRace(fn func(gp *g)) {
	for _, gp := range allgs[:atomic.Loaduintptr((*uintptr)(add(unsafe.Pointer(&allgs), 8)))] {
		fn(gp)
	}
}

// goschedguarded yields the processor like gosched, but also checks
// for forbidden states and opts out of the yield in those cases.
func goschedguarded() {
	if mp := getg().m; mp.locks == 0 && mp.mallocing == 0 && mp.preemptoff == "" {
		Gosched()
	}
}

// A gQueue is a dequeue of Gs linked through g.schedlink. A G can only
// be on one gQueue or gList at a time.
type gQueue struct {
	head guintptr
	tail guintptr
	size int32
}

// A gList is a list of Gs linked through g.schedlink. A G can only be
// on one gQueue or gList at a time.
type gList struct {
	head guintptr
	size int32
}

// pMask is an atomic bitstring with one bit per P.
type pMask []uint32


// stealOrder is for spans; crates/rt has its own for goroutines.
var stealOrder randomOrder

// randomOrder/randomEnum are helper types for randomized work stealing.
// They allow to enumerate all Ps in different pseudo-random orders without repetitions.
// The algorithm is based on the fact that if we have X such that X and GOMAXPROCS
// are coprime, then a sequences of (i + X) % GOMAXPROCS gives the required enumeration.
type randomOrder struct {
	count    uint32
	coprimes []uint32
}

type randomEnum struct {
	i     uint32
	count uint32
	pos   uint32
	inc   uint32
}

func (ord *randomOrder) reset(count uint32) {
	ord.count = count
	ord.coprimes = ord.coprimes[:0]
	for i := uint32(1); i <= count; i++ {
		if gcd(i, count) == 1 {
			ord.coprimes = append(ord.coprimes, i)
		}
	}
}

func (ord *randomOrder) start(i uint32) randomEnum {
	return randomEnum{
		count: ord.count,
		pos:   i % ord.count,
		inc:   ord.coprimes[i/ord.count%uint32(len(ord.coprimes))],
	}
}

func (enum *randomEnum) done() bool {
	return enum.i == enum.count
}

func (enum *randomEnum) next() {
	enum.i++
	enum.pos = (enum.pos + enum.inc) % enum.count
}

func (enum *randomEnum) position() uint32 {
	return enum.pos
}

func gcd(a, b uint32) uint32 {
	for b != 0 {
		a, b = b, a%b
	}
	return a
}

type tracestat struct {
	active bool   // init tracing activation status
	id     uint64 // init goroutine id
	allocs uint64 // heap allocations
	bytes  uint64 // heap allocated bytes
}

var inittrace tracestat // never active

// goschedIfBusy yields the processor like gosched, but only does so if
// there are no idle Ps or if we're on the only P and there's nothing in
// the run queue. In both cases, there is freely available idle time.
func goschedIfBusy() {
	gp := getg()
	// Call gosched if gp.preempt is set; we may be in a tight loop that
	// doesn't otherwise yield.
	if !gp.preempt && sched.npidle.Load() > 0 {
		return
	}
	Gosched()
}

// Temporary variable for stopTheWorld, when it can't write to the stack.
//
// Protected by worldsema.
var stopTheWorldContext worldStop

// ---- what crates/rt/src/proc.rs does

// stopTheWorldWithSema is the core implementation of stopTheWorld. It must be called on the system
// stack, with worldsema held by the user goroutine.
func stopTheWorldWithSema(reason stwReason) worldStop {
	// Other goroutines may scan the stack of this one while it waits for them.
	casGToWaitingForSuspendG(getg().m.curg, _Grunning, waitReasonStoppingTheWorld)
	w := worldStop{reason: reason}
	rt_stop_the_world_with_sema(&w.startedStopping)
	if dt := w.finishedStopping - w.startedStopping; reason.isGC() {
		sched.stwStoppingTimeGC.record(dt)
	} else {
		sched.stwStoppingTimeOther.record(dt)
	}
	casgstatus(getg().m.curg, _Gwaiting, _Grunning)
	return w
}

// rt_stop_the_world_with_sema writes three words, the last fields of worldStop.
//
//go:linkname rt_stop_the_world_with_sema rt_stop_the_world_with_sema
//go:noescape
func rt_stop_the_world_with_sema(times *int64)

func startTheWorldWithSema(now int64, w worldStop) int64 {
	now = rt_start_the_world_with_sema(now)
	if dt := now - w.startedStopping; w.reason.isGC() {
		sched.stwTotalTimeGC.record(dt)
	} else {
		sched.stwTotalTimeOther.record(dt)
	}
	return now
}

//go:linkname rt_start_the_world_with_sema rt_start_the_world_with_sema
func rt_start_the_world_with_sema(now int64) int64

// forEachP calls fn(p) for every P p when p reaches a GC safe point. See the oracle.
func forEachP(reason waitReason, fn func(*p)) {
	systemstack(func() {
		gp := getg().m.curg
		// Mark the user stack as preemptible so that it may be scanned.
		casGToWaitingForSuspendG(gp, _Grunning, reason)
		rt_for_each_p(fn)
		casgstatus(gp, _Gwaiting, _Grunning)
	})
}

//go:linkname rt_for_each_p rt_for_each_p
//go:noescape
func rt_for_each_p(fn func(*p))

// ready marks gp ready to run.
func ready(gp *g, traceskip int, next bool) { rt_ready(gp, next) }

//go:linkname rt_ready rt_ready
func rt_ready(gp *g, next bool)

func injectglist(l *gList) { rt_injectglist(l) }

//go:linkname rt_injectglist rt_injectglist
//go:noescape
func rt_injectglist(l *gList)

func globrunqputbatch(q *gQueue) { rt_globrunqputbatch(q) }

//go:linkname rt_globrunqputbatch rt_globrunqputbatch
//go:noescape
func rt_globrunqputbatch(q *gQueue)

func runqdrain(pp *p) (q gQueue) {
	rt_runqdrain(pp, &q)
	return
}

//go:linkname rt_runqdrain rt_runqdrain
//go:noescape
func rt_runqdrain(pp *p, q *gQueue)

func schedEnableUser(enable bool) { rt_sched_enable_user(enable) }

//go:linkname rt_sched_enable_user rt_sched_enable_user
func rt_sched_enable_user(enable bool)

// pollWork reports whether there is non-background work this P could be doing.
func pollWork() bool { return rt_pollwork() }

//go:linkname rt_pollwork rt_pollwork
func rt_pollwork() bool

func preemptone(pp *p) bool { return rt_preemptone(pp) }

//go:linkname rt_preemptone rt_preemptone
func rt_preemptone(pp *p) bool

// rt_preemptg asks a running goroutine to stop, whose preempt and stackguard0 are already set. The
// thread has a guard of its own, so this has to be repeated, as writes can be lost in a race.
//
//go:linkname rt_preemptg rt_preemptg
func rt_preemptg(gp *g)

func gcount(includeSys bool) int32 { return int32(rt_gcount(includeSys)) }
func mcount() int32                { return int32(rt_threads()) }

// compute populates the schedStatsAggregate with values from the runtime.
func (a *schedStatsAggregate) compute() {
	var s [6]uint64
	rt_sched_stats(&s)
	a.threads, a.gCreated, a.gRunning, a.gRunnable, a.gNonGo, a.gTotal = s[0], s[1], s[2], s[3], s[4], s[5]
	// Compute the number of blocked goroutines. We have to
	// include system goroutines in this count because we included
	// them above.
	if a.gTotal < a.gRunning+a.gRunnable+a.gNonGo {
		a.gWaiting = 0
	} else {
		a.gWaiting = a.gTotal - (a.gRunning + a.gRunnable + a.gNonGo)
	}
}

//go:linkname rt_sched_stats rt_sched_stats
//go:noescape
func rt_sched_stats(s *[6]uint64)

// ---- what crates/rt/src/proc.rs calls (HOOKS in crates/lower/src/link.rs)

// rtProcInit and rtProcDestroy do the parts of (*p).init and destroy in the oracle that concern
// memory.
func rtProcInit(pp *p, id int32) {
	pp.gcw.id = id
	pp.wbBuf.reset()
	if pp.mcache == nil {
		if id == 0 {
			if mcache0 == nil {
				throw("missing mcache?")
			}
			// Use the bootstrap mcache0. Only one P will get
			// mcache0: the one with ID 0.
			pp.mcache = mcache0
		} else {
			pp.mcache = allocmcache()
		}
	}
}

func rtProcDestroy(pp *p) {
	if phase := gcphase; phase != _GCoff {
		println("runtime: p id", pp.id, "destroyed during GC phase", phase)
		throw("P destroyed while GC is running")
	}
	// We should free the queues though.
	pp.gcw.spanq.destroy()
	pp.pinnerCache = nil
	for i := 0; i < pp.mspancache.len; i++ {
		// Safe to call since the world is stopped.
		mheap_.spanalloc.free(unsafe.Pointer(pp.mspancache.buf[i]))
	}
	pp.mspancache.len = 0
	lock(&mheap_.lock)
	pp.pcache.flush(&mheap_.pages)
	unlock(&mheap_.lock)
	freemcache(pp.mcache)
	pp.mcache = nil
	pp.gcAssistTime = 0
	gcCleanups.queued += pp.cleanupsQueued
	pp.cleanupsQueued = 0
}

// rtProcsResized follows a change from old to n processors.
func rtProcsResized(old, n int32, now int64) {
	if old != n {
		work.spanqMask = work.spanqMask.resize(n)
		// Notify the limiter that the amount of procs has changed.
		gcCPULimiter.resetCapacity(now, n)
		stealOrder.reset(uint32(n))
	}
	mcache0 = nil
}

// rtAcquirep performs a deferred mcache flush before this P can allocate from a potentially stale
// mcache.
func rtAcquirep(pp *p) { pp.mcache.prepareForSweep() }

// rtProcIdle is called when pp becomes idle or is used again.
func rtProcIdle(pp *p, now int64, idle bool) {
	if idle {
		if !pp.limiterEvent.start(limiterEventIdle, now) {
			throw("must be able to track idle limiter event")
		}
	} else {
		pp.limiterEvent.stop(limiterEventIdle, now)
	}
}

// rtFindGCWorker returns the mark worker that is to run on pp, if any.
func rtFindGCWorker(pp *p, now int64) *g {
	gp, _ := gcController.findRunnableGCWorker(pp, now)
	return gp
}

// rtAssignGCWorker reports whether pp, which is idle, is to run a mark worker.
func rtAssignGCWorker(pp *p, now int64) bool {
	ok, _ := gcController.assignWaitingGCWorker(pp, now)
	return ok
}

func rtReleaseNextWorker(pp *p) { gcController.releaseNextGCMarkWorker(pp) }

func rtShouldScheduleWorker(pp *p) bool { return gcShouldScheduleWorker(pp) }

// rtNeedIdleWorker reports whether there is work for an idle mark worker.
func rtNeedIdleWorker() bool {
	return gcController.needIdleMarkWorker() && gcShouldScheduleWorker(nil)
}

// rtIdleWorker returns a mark worker for pp, which has nothing else to do.
func rtIdleWorker(pp *p) *g {
	if !gcController.addIdleMarkWorker() {
		return nil
	}
	node := (*gcBgMarkWorkerNode)(gcBgMarkWorkerPool.pop())
	if node == nil {
		gcController.removeIdleMarkWorker()
		return nil
	}
	pp.gcMarkWorkerMode = gcMarkWorkerIdleMode
	return node.gp.ptr()
}

// rtWakeFinalizers makes goroutines ready that run finalizers and cleanups.
func rtWakeFinalizers() {
	if fingStatus.Load()&(fingWait|fingWake) == fingWait|fingWake {
		if gp := wakefing(); gp != nil {
			ready(gp, 0, true)
		}
	}
	if gcCleanups.needsWake() {
		gcCleanups.wake()
	}
}

// rtSysmon is called by sysmon, without a P. It reports whether to wake forcegchelper.
func rtSysmon(now int64) bool {
	if scavenger.sysmonWake.Load() != 0 {
		// Kick the scavenger awake if someone requested it.
		scavenger.wake()
	}
	t := gcTrigger{kind: gcTriggerTime, now: now}
	return t.test()
}

// rtGoroutineEnds flushes assist credit to the global pool. This gives
// better information to pacing if the application is
// rapidly creating an exiting goroutines.
func rtGoroutineEnds(gp *g) {
	assistWorkPerByte := gcController.assistWorkPerByte.Load()
	scanCredit := int64(assistWorkPerByte * float64(gp.gcAssistBytes))
	gcController.bgScanCredit.Add(scanCredit)
	gp.gcAssistBytes = 0
}

// rtAddScannable changes the amount of stack that the pacer expects to be scanned.
func rtAddScannable(pp *p, amount int64) { gcController.addScannableStack(pp, amount) }

// rtTimeToRun records how long a goroutine was runnable before it ran.
func rtTimeToRun(ns int64) { sched.timeToRun.record(ns) }

// rtMinit prepares the Go part of an M, when it first runs the scheduler with a P. Not when it is
// created, as that can happen without a P.
func rtMinit(mp *m) {
	mrandinit(mp)
	mProfStackInit(mp)
}
