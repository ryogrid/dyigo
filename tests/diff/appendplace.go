package main

import (
	"fmt"
	"runtime"
)

// Appends to slices in memory, which store only the length when there is room.

type T struct {
	s    []T
	n    int
	p    *int
	vals []*int
}

type ints []int

type holder struct {
	xs   []int
	ys   ints
	ptrs []*int
	es   []struct{}
}

var global []string

func try(name string, f func()) {
	defer func() {
		if e := recover(); e != nil {
			fmt.Println(name, "panic:", e)
		}
	}()
	f()
}

//go:noinline
func fill(h *holder, n int) {
	for i := range n {
		h.xs = append(h.xs, i)
		h.ys = append(h.ys, i*2)
		x := i
		h.ptrs = append(h.ptrs, &x)
		h.es = append(h.es, struct{}{})
		global = append(global, fmt.Sprint(i))
	}
	h.xs = append(h.xs, 100, 101)
	h.xs = append(h.xs, h.ys...)
}

//go:noinline
func viaPointer() []int {
	var local []int
	q := &local
	for i := range 3 {
		*q = append(*q, i)
	}
	return local
}

//go:noinline
func withGC(p *T) {
	p.vals = append(p.vals, p.p)
	runtime.GC()
	p.s = append(p.s, T{n: cap(p.s)})
}

func g() int { fmt.Println("g runs"); return 7 }

func main() {
	h := &holder{}
	fill(h, 20)
	s := 0
	for _, p := range h.ptrs {
		s += *p
	}
	fmt.Println(h.xs, h.ys, s, len(h.es), len(global), global[19])
	fmt.Println(viaPointer())
	// With y nil, gc gives a length of 0 (it stores the header first, and the element overwrites it); the specification, and dyigo for a
	// slice in the frame, 1. See design/o3/02-append-in-place.md.
	for _, y := range [][]T{{{n: 9}}} {
		a := make([]T, 1, 4)
		a[0].s = a[:0]
		a[0].s = append(a[0].s, T{s: y, n: 1})
		fmt.Println(len(a[0].s), cap(a[0].s) >= len(a[0].s), a[0].n)
	}
	x := 3
	p := &T{p: &x}
	withGC(p)
	fmt.Println(len(p.vals), *p.vals[0], p.s[0].n)
	arr := [][]int{{1}, {2}}
	i := 5
	try("index", func() { arr[i] = append(arr[i], g()) })
	var q *holder
	try("nil", func() { q.xs = append(q.xs, g()) })
	arr[1] = append(arr[1], 3, 4)
	m := map[string][]int{}
	for j := range 5 {
		m["k"] = append(m["k"], j)
	}
	c := []int{}
	add := func(v int) { c = append(c, v) }
	for j := range 40 {
		add(j)
	}
	h2 := &holder{}
	h2.xs = append(h.xs[:1], 7)
	fmt.Println(arr, m, len(c), c[39], h2.xs, h.xs[:3])
}
