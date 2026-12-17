// New objects are zeroed, aligned and of known size, and removable if unused (design/llvm-hints/01).

package main

import (
	"fmt"
	"runtime"
	"unsafe"
)

type T struct {
	a, b int
	c    [5]byte
}

type small struct{ x, y uint16 }

var sink *T
var sinks []*small

//go:noinline
func touch(p *T) { p.a += 100 }

func fresh(q *int) int {
	p := new(T)
	sink = p
	*q = 7 // through another pointer
	return p.a + p.b + int(p.c[4])
}

func escaped(q *int) int {
	p := new(T)
	touch(p)   // writes it
	return p.a // not zero
}

func unused(n int) int {
	s := 0
	for i := range n {
		p := new(T) // dead
		p.a = i
		s += i
	}
	return s
}

func cond(xs []int) int {
	p := &T{a: 3, b: 4}
	sink = p
	s := 0
	for _, x := range xs {
		if x > 0 {
			s += p.b
		}
	}
	return s
}

func tiny(n int) int {
	s := 0
	for i := range n {
		v := &small{uint16(i), uint16(i * 2)}
		sinks = append(sinks, v)
		s += int(v.x) + int(v.y)
	}
	for _, v := range sinks {
		if unsafePointer(v)%2 != 0 {
			s = -1
		}
	}
	return s
}

// Objects with pointers above 512 bytes start after a header of 8 bytes: only 8-aligned.
type big struct {
	p    *int
	buf  [1100]byte
	a, b [2]int64
	n    int
}

var bigs []*big

func header(n int) int64 {
	s := int64(0)
	for i := range n {
		b := &big{n: i}
		b.a = [2]int64{int64(i), 2}
		b.b = [2]int64{3, int64(i)}
		bigs = append(bigs, b)
		s += b.a[0] + b.b[1] + int64(b.n)
	}
	return s
}

func main() {
	fmt.Println(header(5))
	var q int
	fmt.Println(fresh(&q), q, escaped(&q), unused(10), cond([]int{1, -1, 2}), tiny(20))
	var m runtime.MemStats
	runtime.ReadMemStats(&m)
	a := m.Mallocs
	unused(1000)
	runtime.ReadMemStats(&m)
	fmt.Println(m.Mallocs-a < 1001)
}

func unsafePointer(v *small) uintptr { return uintptr(unsafe.Pointer(v)) }
