package main

import (
	"fmt"
	"runtime"
	"strconv"
)

// Calls of the runtime with attributes for what they do to memory: lookups that may be merged, allocations that write
// nothing the program sees, and the places where that must not change what the program does.

type node struct {
	next *node
	v    int
	s    string
}

type keyed struct {
	a any
	n int
}

var global = map[string]int{"a": 1}
var sink []*node

//go:noinline
func twice(m map[string]int, k string) (int, int) {
	a := m[k]
	m["b"] = a + 1
	return a, m[k] + m["b"]
}

//go:noinline
func throughPointer(m map[string]int, p *map[string]int) (int, int) {
	a := m["a"]
	(*p)["a"] = 10
	return a, m["a"]
}

//go:noinline
func loop(m map[int]int, n int) (t int) {
	for i := range n {
		t += m[i%3]
		if i == 5 {
			m[1] = 100
		}
	}
	return
}

//go:noinline
func unused(m map[keyed]int, k keyed) (r string) {
	defer func() {
		if e := recover(); e != nil {
			r = fmt.Sprint("panic: ", e)
		}
	}()
	_ = m[k]
	return "no panic"
}

//go:noinline
func makePanics(n int) (r int) {
	defer func() {
		if e := recover(); e != nil {
			r *= 10
		}
	}()
	r = 1
	_ = make([]byte, n)
	r = 2
	return
}

//go:noinline
func appendPanics(s []*node, n int) (r int) {
	defer func() { recover() }()
	r = 3
	s = append(s, make([]*node, n)...)
	r = len(s)
	return
}

func generic[K comparable](m map[K]int, k K) (r string) {
	defer func() {
		if e := recover(); e != nil {
			r = "generic panic"
		}
	}()
	m[k] = 1
	return fmt.Sprint(m[k])
}

//go:noinline
func storesAround(old *node, n int) *node {
	var last *node
	for i := range n {
		x := &node{v: i, s: strconv.Itoa(i)}
		if i%2 == 0 {
			old.next = x
		} else {
			x.next = old.next
			old.next = &node{next: x, v: -i}
		}
		last = x
		runtime.Gosched()
	}
	return last
}

//go:noinline
func fresh(p *node) int {
	a := p.v
	q := &node{v: 7}
	q.next = p
	b := p.v
	sink = append(sink, q)
	return a + b + q.v
}

func main() {
	m := map[string]int{"a": 1}
	fmt.Println(twice(m, "a"))
	fmt.Println(throughPointer(m, &m))
	fmt.Println(loop(map[int]int{0: 1, 1: 2, 2: 3}, 10))
	fmt.Println(unused(map[keyed]int{}, keyed{a: 1}))
	fmt.Println(unused(map[keyed]int{}, keyed{a: []int{1}}))
	fmt.Println(makePanics(3), makePanics(-1))
	fmt.Println(appendPanics(nil, 2), appendPanics(nil, -1))
	fmt.Println(generic(map[any]int{}, any(1)), generic(map[any]int{}, any(map[int]int{})))
	fmt.Println(generic(map[[1]any]int{}, [1]any{[]byte{}}))
	old := &node{}
	for range 20 {
		go func() {
			for range 100 {
				sink = append(sink[:0], &node{s: "garbage"})
			}
		}()
		l := storesAround(old, 50)
		n := 0
		for x := old.next; x != nil && n < 1000; x = x.next {
			n++
		}
		if l.s != "49" || n == 0 {
			fmt.Println("bad", l.s, n)
		}
	}
	fmt.Println(fresh(&node{v: 2}))
	fmt.Println(global["a"])
}
