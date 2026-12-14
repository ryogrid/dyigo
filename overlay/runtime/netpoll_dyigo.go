package runtime

import "unsafe"

// What netpoll.go and netpoll_epoll.go need from the scheduler. Goroutines are threads, so
// a thread of the runtime waits in epoll_wait for all others.

func netpollGenericInit() {
	if netpollInited.Load() != 0 {
		return
	}
	lock(&netpollInitLock)
	if netpollInited.Load() == 0 {
		netpollinit()
		f := netpollLoop
		rt_go_system(*(*unsafe.Pointer)(unsafe.Pointer(&f)))
		netpollInited.Store(1)
	}
	unlock(&netpollInitLock)
}

func netpollLoop() {
	rt_background()
	for {
		list, delta := netpoll(-1)
		for list.head != nil {
			gp := list.head
			list.head = gp.schedlink
			goready(gp, 0)
		}
		netpollAdjustWaiters(delta)
	}
}

type gList struct {
	head *g
}

func (l *gList) push(gp *g) {
	gp.schedlink = l.head
	l.head = gp
}

type waitReason uint8
type traceBlockReason uint8

const (
	waitReasonIOWait waitReason       = 2
	traceBlockNet    traceBlockReason = 3
)

// gopark blocks the goroutine until goready, unless unlockf returns false. It is for waiting
// for events from outside of the program, so it never counts as a deadlock.
func gopark(unlockf func(*g, unsafe.Pointer) bool, lock unsafe.Pointer, reason waitReason, traceReason traceBlockReason, traceskip int) {
	gp := getg()
	if unlockf(gp, lock) {
		rt_semacquire_external(&gp.wakeups)
	}
}

// goready wakes a goroutine, also if it is only about to block.
func goready(gp *g, traceskip int) { rt_semrelease(&gp.wakeups) }

func (t *timer) init(f func(arg any, seq uintptr, delta int64), arg any) {
	t.f = f
	t.arg = arg
}

func (t *timer) modify(when, period int64, f func(arg any, seq uintptr, delta int64), arg any, seq uintptr) {
	t.f = f
	t.arg = arg
	rt_timer_modify(t, when, period, seq)
}

func (t *timer) stop() bool { return t.reset(0, 0) }

type lockRank int

const (
	lockRankNetpollInit lockRank = iota
	lockRankPollCache
	lockRankPollDesc
)

func lockInit(l *mutex, rank lockRank) {}

const (
	_EINTR  = 4
	_EAGAIN = 11
)

func read(fd int32, p unsafe.Pointer, n int32) int32 { return rt_read(fd, p, n) }

// makeArg converts pd to an interface. Interfaces hold pointers to types that are not in
// the heap like any other pointer here.
func (pd *pollDesc) makeArg() (i any) { return pd }
