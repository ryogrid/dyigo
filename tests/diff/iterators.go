package main

import (
	"fmt"
	"maps"
	"os"
	"runtime"
	"slices"
	"sort"
)

// Range-over-func loops over iterator constructors: the iterator is inlined and nothing is allocated.

//go:noinline
func sum(s []int) int {
	t := 0
	for v := range slices.Values(s) {
		t += v
	}
	return t
}

//go:noinline
func weighted(s []int) int {
	t := 0
	for i, v := range slices.All(s) {
		if v < 0 {
			continue
		}
		if i > 5 {
			break
		}
		t += i * v
	}
	return t
}

func gen(n int) func(func(int) bool) {
	return func(yield func(int) bool) {
		for i := range n {
			if !yield(i * i) {
				return
			}
		}
	}
}

//go:noinline
func squares(n int) (t int) {
	for v := range gen(n) {
		if v > 50 {
			return t + 1000
		}
		t += v
	}
	return
}

//go:noinline
func withDefer(s []int) (out []string) {
	for v := range slices.Values(s) {
		defer func() { out = append(out, fmt.Sprint(v)) }()
	}
	return nil
}

//go:noinline
func panics(s []int) (r any) {
	defer func() { r = recover() }()
	for v := range slices.Values(s) {
		_ = 10 / v
	}
	return "none"
}

func allocs(f func()) uint64 {
	var a, b runtime.MemStats
	runtime.ReadMemStats(&a)
	for range 100 {
		f()
	}
	runtime.ReadMemStats(&b)
	return (b.Mallocs - a.Mallocs) / 100
}

func main() {
	s := []int{1, 2, 3, -4, 5, 6, 7, 8}
	fmt.Println(sum(s), weighted(s), squares(5), squares(20), withDefer([]int{1, 2, 3}), panics([]int{1, 0}), panics(s))
	m := map[string]int{"a": 1, "b": 2, "c": 3}
	keys := slices.Collect(maps.Keys(m))
	sort.Strings(keys)
	fmt.Println(keys, slices.Sorted(maps.Values(m)))
	x := 0
	// Allocations differ by optimisation level; DYIGO_ALLOCS prints them (none for both with -O).
	a, b := allocs(func() { x += sum(s) }), allocs(func() { x += weighted(s) })
	if os.Getenv("DYIGO_ALLOCS") != "" {
		fmt.Println(a, b)
	}
	fmt.Println(x)
}
