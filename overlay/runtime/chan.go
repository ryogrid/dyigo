package runtime

import (
	"internal/abi"
	"unsafe"
)

// Channels are implemented by crates/rt/src/chan.rs. These are the entry points
// of package reflect. Oracle: chan.go, select.go.

type hchan struct{}

//go:linkname reflect_makechan reflect.makechan
func reflect_makechan(t *chantype, size int) unsafe.Pointer { return rt_makechan(t.Elem, size) }

type scase struct {
	c    unsafe.Pointer
	elem unsafe.Pointer
	send uint64
}

//go:linkname reflect_chansend reflect.chansend0
func reflect_chansend(c unsafe.Pointer, elem unsafe.Pointer, nb bool) (selected bool) {
	var ok bool
	s := scase{c, elem, 1}
	return rt_select(unsafe.Pointer(&s), 1, !nb, &ok) == 0
}

//go:linkname reflect_chanrecv reflect.chanrecv
func reflect_chanrecv(c unsafe.Pointer, nb bool, elem unsafe.Pointer) (selected bool, received bool) {
	s := scase{c, elem, 0}
	selected = rt_select(unsafe.Pointer(&s), 1, !nb, &received) == 0
	return
}

//go:linkname reflect_chanlen reflect.chanlen
func reflect_chanlen(c unsafe.Pointer) int { return rt_chanlen(c) }

//go:linkname reflectlite_chanlen internal/reflectlite.chanlen
func reflectlite_chanlen(c unsafe.Pointer) int { return rt_chanlen(c) }

//go:linkname reflect_chancap reflect.chancap
func reflect_chancap(c unsafe.Pointer) int { return rt_chancap(c) }

//go:linkname reflect_chanclose reflect.chanclose
func reflect_chanclose(c unsafe.Pointer) { rt_close(c) }

// A runtimeSelect is a single case passed to rselect.
// This must match ../reflect/value.go:/runtimeSelect
type runtimeSelect struct {
	dir selectDir
	typ unsafe.Pointer // channel type (not used here)
	ch  unsafe.Pointer // channel
	val unsafe.Pointer // ptr to data (SendDir) or ptr to receive buffer (RecvDir)
}

// These values must match ../reflect/value.go:/SelectDir.
type selectDir int

const (
	_             selectDir = iota
	selectSend              // case Chan <- Send
	selectRecv              // case <-Chan:
	selectDefault           // default
)

//go:linkname reflect_rselect reflect.rselect
func reflect_rselect(cases []runtimeSelect) (chosen int, recvOK bool) {
	dflt := -1
	sel := make([]scase, 0, len(cases)+1)
	index := make([]int, 0, len(cases))
	for i, rc := range cases {
		switch rc.dir {
		case selectDefault:
			dflt = i
			continue
		case selectSend:
			sel = append(sel, scase{rc.ch, rc.val, 1})
		case selectRecv:
			sel = append(sel, scase{rc.ch, rc.val, 0})
		}
		index = append(index, i)
	}
	i := rt_select(unsafe.Pointer(unsafe.SliceData(sel)), len(sel), dflt < 0, &recvOK)
	if i < 0 {
		return dflt, false
	}
	return index[i], recvOK && sel[i].send == 0
}

var _ abi.Type
