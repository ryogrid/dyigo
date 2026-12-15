//go:build go1.22

package main

import (
	"fmt"
	"math"
	"runtime"
)

// Loops that clear maps, slices and arrays, which become clear; and those that must stay loops.

type rec struct {
	p *int
	s string
	n int
}

type F struct{ f float64 }

func delete2[K comparable](m map[K]int) {
	for k := range m {
		delete(m, k)
	}
}

func zeroAll() {
	x := 5
	bs := []byte("hello")
	for i := range bs {
		bs[i] = 0
	}
	ps := []*int{&x, &x}
	for i := range ps {
		ps[i] = nil
	}
	rs := []rec{{&x, "a", 1}, {nil, "b", 2}}
	for i := range rs {
		rs[i] = rec{}
	}
	var arr [4]string
	arr[2] = "x"
	for i := range arr {
		arr[i] = ""
	}
	pa := &[3]rec{{n: 1}, {n: 2}, {n: 3}}
	for i := range pa {
		pa[i] = rec{}
	}
	runtime.GC()
	fmt.Println(bs, ps, rs, arr, *pa)
	as := []any{1, "a", nil}
	for i := range as {
		as[i] = 0
	}
	ss := [][]int{{1}, nil}
	for i := range ss {
		ss[i] = []int{}
	}
	is := []int{1, 2, 3}
	for i := range is {
		is[i] = 1
	}
	other := []int{4, 5, 6}
	for i := range is {
		other[i] = 0
	}
	es := []F{{1}, {2}}
	for i := range es {
		es[i] = F{}
	}
	fmt.Println(as, ss, ss[0] == nil, is, other, es)
	// A nil *[0]int: gc panics in the loop that clears it, which runs no round; dyigo does not (design/o2/08-clear-idioms.md).
	defer func() { fmt.Println("recovered:", recover()) }()
	var np4 *[4]int
	for i := range np4 {
		np4[i] = 0
	}
}

func main() {
	m := map[string]int{"a": 1, "b": 2}
	for k := range m {
		delete(m, k)
	}
	fm := map[float64]int{math.NaN(): 1, 1: 2}
	for k := range fm {
		delete(fm, k)
	}
	im := map[any]int{math.NaN(): 1, "s": 2}
	for k := range im {
		delete(im, k)
	}
	sm := map[F]int{{math.NaN()}: 1, {1}: 2}
	for k := range sm {
		delete(sm, k)
	}
	var nm map[int]int
	for k := range nm {
		delete(nm, k)
	}
	gm, gf := map[string]int{"x": 1}, map[float64]int{math.NaN(): 3, 2: 4}
	delete2(gm)
	delete2(gf)
	delete := func(map[int]int, int) {}
	um := map[int]int{1: 1}
	for k := range um {
		delete(um, k)
	}
	fmt.Println(len(m), len(fm), len(im), len(sm), len(nm), len(gm), len(gf), len(um))
	zeroAll()
}
