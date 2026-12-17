// Pointers to structs with pointers may be read ahead unless nil; itab and func value words are never nil
// (design/llvm-hints/06).

package main

import (
	"fmt"
	"unsafe"
)

type node struct {
	next *node
	val  int
	w    int
}

//go:noinline
func sum(p *node, xs []int) int {
	s := p.val
	for _, x := range xs {
		if x > 0 {
			s += p.w // may leave the loop
		}
	}
	return s
}

//go:noinline
func first(p *node) *node { return p.next }

type shape interface{ area() int }
type sq struct{ n int }

func (s sq) area() int { return s.n * s.n }

//go:noinline
func total(ss []shape, f func(int) int) int {
	t := 0
	for _, s := range ss {
		t += f(s.area())
	}
	return t
}

// A header without pointers over a shorter buffer, read within bounds.
type hdr struct {
	kind uint16
	n    uint16
	rest [12]byte
}

//go:noinline
func kindOf(b []byte) uint16 { return (*hdr)(unsafe.Pointer(&b[0])).kind }

func nilArg() (r string) {
	defer func() { r = fmt.Sprint(recover()) }()
	var p *node
	return fmt.Sprint(sum(p, []int{1}))
}

func main() {
	n := &node{next: &node{val: 9}, val: 1, w: 2}
	fmt.Println(sum(n, []int{1, -1, 3}), first(n).val, first(first(n)) == nil)
	fmt.Println(total([]shape{sq{2}, sq{3}}, func(x int) int { return x + 1 }))
	fmt.Println(kindOf([]byte{7, 0, 1, 0}))
	fmt.Println(nilArg())
}
