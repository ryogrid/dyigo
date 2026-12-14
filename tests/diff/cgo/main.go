// Values and calls between Go and C.
package main

/*
#cgo CFLAGS: -Wall -DLIMIT=12 "-DSPACE=1 + 2"
#include "lib.h"
#include <stdarg.h>
#include <unistd.h>

static int vsum(int n, ...) {
	va_list l;
	int sum = 0;
	va_start(l, n);
	while (n-- > 0) sum += va_arg(l, int);
	va_end(l);
	return sum;
}
static int vsum3(int a, int b, int c) { return vsum(3, a, b, c); }
static any_t make_any(float f) { any_t a; memset(&a, 0, sizeof a); a.f = f; return a; }
static struct node *push(struct node *next, int v) {
	struct node *n = malloc(sizeof *n);
	n->value = v; n->next = next; n->type = v * v;
	return n;
}
static int bits_sum(bits b) { return b.lo * 100 + b.hi * 10 + b.after; }
static bits bits_make(void) { bits b = { 5, 17, 3 }; return b; }
static double complex square(double complex c) { return c * c; }
static bool negate(bool b) { return !b; }
static enum color next_color(enum color c) { return c == RED ? GREEN : BLUE; }
static size_kind other(size_kind k) { return k == BIG ? SMALL : BIG; }
static int sum(int *p, int n) { int s = 0; while (n-- > 0) s += *p++; return s; }
static packed make_packed(void) { packed p = { 'x', 'y', 77, -3 }; return p; }
static void say(const char *s) { printf("%s\n", s); fflush(stdout); }
static unsigned long long u64max(void) { return ~0ull; }
static void nothing(void) { errno = ENOENT; }
#define VERSION "1.2"
#define RATIO 2.5
#define SHIFTED (1u << 20)

#cgo noescape sum
#cgo nocallback add
*/
import "C"

import (
	"cgotest/sub"
	"errors"
	"fmt"
	"runtime"
	"runtime/cgo"
	"syscall"
	"unsafe"
)

func values() {
	m := C.mixed_twice(C.mixed{a: -3, b: 1 << 40, c: 1.5, name: [5]C.char{'a', 'b'}})
	fmt.Println(m.a, m.b, m.c, C.GoString(&m.name[0]), unsafe.Sizeof(m), unsafe.Offsetof(m.b))
	var l C.large
	l.bytes[299] = 7
	l = C.large_fill(l, 2)
	fmt.Println(l.bytes[0], l.bytes[299], l.sum, unsafe.Sizeof(l))
	fmt.Println(C.many(-1, 2, -3, 4.5, 5.5, -6, unsafe.Pointer(&m), 250, 9, -10))

	u := C.make_any(1)
	fmt.Println(len(u), *(*uint32)(unsafe.Pointer(&u)), u)
	fmt.Println(C.bits_sum(C.bits_make()), C.bits_make().after, unsafe.Sizeof(C.bits{}))
	p := C.make_packed()
	fmt.Println(p.c, p.s, unsafe.Sizeof(p))

	var c C.enum_color = C.RED
	c = C.next_color(c)
	fmt.Println(c, C.next_color(c), C.BLUE, C.other(C.BIG), C.SMALL, uint32(C.enum_color(C.GREEN)))
	fmt.Println(C.square(complex(1, 2)), C.negate(true), C.negate(false), C.u64max())
	fmt.Println(C.VERSION, C.RATIO, C.SHIFTED, C.LIMIT, C.SPACE, C.sizeof_large, C.sizeof_int)
	fmt.Printf("%T %T %T\n", c, m, C.size_t(0))

	var list *C.struct_node
	for i := range 4 {
		list = C.push(list, C.int(i))
	}
	for list != nil {
		fmt.Print(list.value, " ", list._type, "; ")
		next := list.next
		C.free(unsafe.Pointer(list))
		list = next
	}
	fmt.Println(C.opaque_get(C.opaque_new(42)), C.from_asm(13), C.from_cxx(21), sub.Scale(16), sub.Add(5, 3), C.add(5, 3))
}

func arrays() {
	fmt.Println(C.table, len(C.table), C.GoString(C.greeting))
	s := unsafe.Slice(&C.table[0], 6)
	s[2] = 100
	fmt.Println(C.sum(&C.table[0], 6), C.sum(&s[3], 3), s[1:4])
	goes := []C.int{1, 2, 3, 4}
	fmt.Println(C.sum(&goes[0], 4), C.sum((*C.int)(unsafe.Pointer(unsafe.SliceData(goes[2:]))), 2), C.vsum3(1, 2, 3))

	str := C.CString("héllo\x00hidden")
	defer C.free(unsafe.Pointer(str))
	fmt.Printf("%q %q %v %d\n", C.GoString(str), C.GoStringN(str, 8), C.GoBytes(unsafe.Pointer(str), 3), C.strlen(str))
	C.say(str)
	b := C.CBytes([]byte{1, 2, 3})
	fmt.Println(C.GoBytes(b, 3), C.GoString(nil) == "")
	C.free(b)
}

func errnos() {
	n, err := C.half(10)
	fmt.Println(n, err)
	n, err = C.half(11)
	fmt.Println(n, err, err == syscall.EINVAL, errors.Is(err, syscall.EINVAL))
	_, err = C.nothing()
	fmt.Println(err)
}

func pointers() {
	fmt.Println(C.apply(C.binary(C.add), 20, 3), C.apply(C.binary(C.goSub), 20, 3))
	f := C.binary(nil)
	fmt.Println(f == nil, C.binary(C.add) == C.binary(C.add))

	h := cgo.NewHandle(map[string]int{"x": 5})
	fmt.Println(C.goHandle(C.uintptr_t(h)))
	h.Delete()

	// C may keep a pointer to a pinned object.
	var pin runtime.Pinner
	x := new(int)
	*x = 12
	pin.Pin(x)
	where := (*unsafe.Pointer)(C.calloc(1, 8))
	C.store(where, unsafe.Pointer(x))
	x = nil
	for range 3 {
		runtime.GC()
	}
	fmt.Println(*(*int)(*where))
	pin.Unpin()
	C.free(unsafe.Pointer(where))
}

func main() {
	values()
	arrays()
	errnos()
	pointers()
	calls()
	checks()
}
