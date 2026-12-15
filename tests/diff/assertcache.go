package main

import (
	"fmt"
	"runtime"
	"sync"
)

// Assertions to interfaces at places that see many dynamic types: the caches of several entries grow.

type Namer interface{ Name() string }
type Sizer interface{ Size() int }

type A struct{ n int }
type B struct{ s string }
type C []int
type D map[int]int
type E float64
type F struct{ A }
type G struct{ x, y int }
type H int

func (a A) Name() string  { return fmt.Sprint("A", a.n) }
func (b *B) Name() string { return "B" + b.s }
func (c C) Name() string  { return fmt.Sprint("C", len(c)) }
func (c C) Size() int     { return len(c) }
func (d D) Size() int     { return len(d) }
func (e E) Name() string  { return fmt.Sprint("E", float64(e)) }
func (g G) Size() int     { return g.x + g.y }

//go:noinline
func name(x any) string {
	if n, ok := x.(Namer); ok {
		return n.Name()
	}
	return "-"
}

//go:noinline
func size(x any) int {
	defer func() { recover() }()
	return x.(Sizer).Size()
}

//go:noinline
func both(n Namer) (s int) {
	if z, ok := n.(Sizer); ok {
		s = z.Size()
	}
	return
}

//go:noinline
func conv(n any) (s Sizer) {
	switch v := n.(type) {
	case Namer:
		return nil
	case Sizer:
		return v
	}
	return nil
}

func main() {
	vals := []any{A{1}, &B{"b"}, C{1, 2}, D{1: 1}, E(2.5), F{A{3}}, G{1, 2}, H(4), nil, 7, "s", 1.5, []int{}, struct{}{}}
	for k := range 40 {
		vals = append(vals, [1]int{k}) // not of interest, but types
	}
	counts := map[string]int{}
	total := 0
	for round := range 3000 {
		for _, v := range vals {
			counts[name(v)]++
			total += size(v)
			if n, ok := v.(Namer); ok {
				total += both(n)
			}
			if s := conv(v); s != nil {
				total += s.Size()
			}
		}
		if round%500 == 0 {
			runtime.GC()
			junk := make([][]byte, 0, 1000)
			for range 1000 {
				junk = append(junk, make([]byte, 24))
			}
			_ = junk
		}
	}
	fmt.Println(len(counts), counts["A1"], counts["Bb"], counts["-"], total)
	var wg sync.WaitGroup
	var mu sync.Mutex
	sum := 0
	for g := range 8 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			s := 0
			for i := range 20000 {
				v := vals[(i*7+g)%len(vals)]
				s += len(name(v)) + size(v)
			}
			mu.Lock()
			sum += s
			mu.Unlock()
		}()
	}
	wg.Wait()
	fmt.Println(sum)
	var nn Namer
	_, ok := nn.(Sizer)
	fmt.Println(ok, name(nil))
	defer func() { fmt.Println("panic:", recover()) }()
	var x any = H(1)
	_ = x.(Namer)
}
