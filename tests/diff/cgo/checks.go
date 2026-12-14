package main

// #include <stdlib.h>
// struct holder { void *p; int n; };
// static void take(void *p) {}
// static void take_holder(struct holder *h) {}
// static void take_ints(int *p) {}
import "C"

import (
	"fmt"
	"runtime"
	"runtime/cgo"
	"unsafe"
)

func handleValue(h uintptr) C.int {
	return C.int(cgo.Handle(h).Value().(map[string]int)["x"])
}

type list struct {
	next *list
	n    int
}

var global = &list{}

func check(name string, f func()) {
	defer func() { fmt.Println(name, recover()) }()
	f()
}

// The rules for pointers passed to C (cgoCheckPointer).
func checks() {
	one, two := &list{}, &list{next: &list{}}
	check("flat", func() { C.take(unsafe.Pointer(one)) })
	check("nested", func() { C.take(unsafe.Pointer(two)) })
	check("pinned", func() {
		var p runtime.Pinner
		defer p.Unpin()
		p.Pin(two.next)
		C.take(unsafe.Pointer(two))
	})
	check("unpinned", func() { C.take(unsafe.Pointer(two)) })
	check("field", func() { C.take_holder(&C.struct_holder{p: unsafe.Pointer(one)}) })
	check("C memory", func() {
		p := C.malloc(8)
		C.take_holder(&C.struct_holder{p: p})
		C.free(p)
	})
	check("int in struct", func() { C.take_ints(&(&C.struct_holder{p: unsafe.Pointer(one)}).n) })
	s := []*list{one}
	check("slice", func() { C.take(unsafe.Pointer(&s[0])) })
	check("array", func() { C.take(unsafe.Pointer(&[2]unsafe.Pointer{nil, unsafe.Pointer(one)}[1])) })
	check("string", func() { t := string(fmt.Append(nil, "text", one.n)); C.take(unsafe.Pointer(&t)) })
	check("global", func() { C.take(unsafe.Pointer(&global)) })
	check("handle", func() { cgo.Handle(12345).Value() })
	check("pin", func() { new(runtime.Pinner).Pin(5) })
}
