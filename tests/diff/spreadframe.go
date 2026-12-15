package main

import (
	"fmt"
	"runtime"
)

// Appends of a spread onto empty slices that do not escape use the array in the frame when they fit.

type P struct{ v int }

//go:noinline
func sum(xs []int) (s int) {
	for _, x := range xs {
		s += x
	}
	return
}

//go:noinline
func join(a, b []string) int {
	all := append(append([]string{}, a...), b...)
	n := 0
	for _, s := range all {
		n += len(s)
	}
	all[0] = "changed"
	return n + len(all)
}

//go:noinline
func ptrs(ps []*P) int {
	c := append([]*P(nil), ps...)
	runtime.GC()
	s := 0
	for _, p := range c {
		s += p.v
	}
	return s
}

//go:noinline
func clone(s []int) []int { return append(s[:0:0], s...) }

//go:noinline
func ints(xs []int) int {
	t := append([]int(nil), xs...)
	t = append(t, 100)
	return sum(t)
}

func main() {
	for n := range 7 {
		xs := make([]int, n)
		for i := range xs {
			xs[i] = i + 1
		}
		fmt.Println(n, ints(xs), clone(xs), len(clone(nil)), clone(nil) == nil)
	}
	fmt.Println(join([]string{"ab"}, nil), join([]string{"a", "b"}, []string{"c"}), join([]string{"x"}, []string{"yy", "zzz", "w"}))
	ps := []*P{{1}, {2}, {3}, {4}, {5}}
	for n := range 6 {
		fmt.Println(ptrs(ps[:n]))
	}
	keep := clone([]int{7, 8})
	runtime.GC()
	fmt.Println(keep)
	var ms runtime.MemStats
	runtime.ReadMemStats(&ms)
	before := ms.Mallocs
	t := 0
	for i := range 1000 {
		t += ints([]int{i, 1})
	}
	runtime.ReadMemStats(&ms)
	fmt.Println(t, ms.Mallocs-before < 500)
}
