package runtime

import (
	"internal/runtime/atomic"
	"unsafe"
)

// netpoll itself is in crates/rt/src/netpoll.rs, because threads run it that have no P, and so
// must not allocate. This is the rest of netpoll_epoll.go.

func netpollGenericInit() {
	if netpollInited.Load() == 0 {
		lockInit(&netpollInitLock, lockRankNetpollInit)
		lock(&netpollInitLock)
		if netpollInited.Load() == 0 {
			netpollinit()
			rt_netpoll_init(epfd, netpollEventFd, &netpollWaiters, unsafe.Offsetof(pollDesc{}.fdseq))
			netpollInited.Store(1)
		}
		unlock(&netpollInitLock)
	}
}

//go:linkname rt_netpoll_init rt_netpoll_init
func rt_netpoll_init(epfd int32, eventfd uintptr, waiters *atomic.Uint32, fdseq uintptr)

//go:linkname rt_netpoll_break rt_netpoll_break
func rt_netpoll_break()

func netpollBreak() { rt_netpoll_break() }

func netpoll(delay int64) (gList, int32) {
	throw("netpoll is in crates/rt")
	return gList{}, 0
}

const (
	_EINTR  = 4
	_EAGAIN = 11
)

func read(fd int32, p unsafe.Pointer, n int32) int32 { return rt_read(fd, p, n) }

// makeArg converts pd to an interface. Interfaces hold pointers to types that are not in
// the heap like any other pointer here.
func (pd *pollDesc) makeArg() (i any) { return pd }
