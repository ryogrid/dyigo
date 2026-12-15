package main

import (
	"fmt"
	"math"
	"runtime"
)

// make followed by copy, made in one call; and the forms that must stay apart.

type pt struct {
	p *int
	n int
}

func try(name string, f func() string) {
	defer func() {
		if e := recover(); e != nil {
			fmt.Println(name, "panic:", e)
		}
	}()
	fmt.Println(name, f())
}

//go:noinline
func clone(s []byte, n int) ([]byte, int) {
	m := make([]byte, n)
	c := copy(m, s)
	return m, c
}

//go:noinline
func fromString(s string) []byte {
	b := make([]byte, len(s))
	copy(b, s)
	return b
}

//go:noinline
func pointers(s []pt, n int) []pt {
	m := make([]pt, n)
	copy(m, s)
	runtime.GC()
	return m
}

//go:noinline
func assign(s []int) []int {
	var m []int
	m = make([]int, len(s)+1)
	copy(m, s)
	return m
}

//go:noinline
func self(m []int) []int {
	old := m
	m = make([]int, len(m))
	copy(m, old)
	return m
}

//go:noinline
func badOrder(s []int, n, j int) []int {
	m := make([]int, n)
	copy(m, s[:j])
	return m
}

//go:noinline
func constant() []byte {
	b := make([]byte, 5)
	copy(b, "hello world")
	return b
}

//go:noinline
func big(n uint64) []byte {
	m := make([]byte, n)
	copy(m, "x")
	return m
}

//go:noinline
func captured(s []int) func() []int {
	m := make([]int, 3)
	copy(m, s)
	f := func() []int { return m }
	m = append(m, 9)
	return f
}

func onStack(s []int) int {
	m := make([]int, 4)
	n := copy(m, s)
	return m[0] + n
}

func main() {
	src := []byte("abcdef")
	for _, n := range []int{0, 3, 6, 9} {
		m, c := clone(src, n)
		fmt.Println(n, string(m), len(m), cap(m), c, m)
	}
	m, c := clone(nil, 4)
	fmt.Println(m, c)
	fmt.Println(string(fromString("héllo")), fromString(""))
	x, y := 1, 2
	ps := pointers([]pt{{&x, 1}, {&y, 2}}, 3)
	fmt.Println(*ps[0].p, *ps[1].p, ps[2].p == nil, len(ps))
	fmt.Println(assign([]int{1, 2}), self([]int{4, 5, 6}), string(constant()))
	try("negative", func() string { return fmt.Sprint(clone(src, -1)) })
	try("bad order", func() string { return fmt.Sprint(badOrder([]int{1, 2}, -1, 5)) })
	try("bad order 2", func() string { return fmt.Sprint(badOrder([]int{1, 2}, 2, 5)) })
	try("too big", func() string { b := big(math.MaxUint64); return fmt.Sprint(len(b)) })
	try("too big 2", func() string { b := big(1 << 62); return fmt.Sprint(len(b)) })
	fmt.Println(captured([]int{7, 8, 9, 10})(), onStack([]int{3, 4}))
}
