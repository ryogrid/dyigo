package main

import (
	"fmt"
	"math"
	"runtime"
)

// m[k] = append(m[k], ...) with one lookup: the same results and the same panics as with two.

type holder struct{ m map[string][]int }
type key struct{ a, b int }

var a3 = []int{1, 2, 3}
var nilp *int

func try(name string, f func()) {
	defer func() {
		if e := recover(); e != nil {
			fmt.Println(name, "panic:", e)
		}
	}()
	f()
}

func main() {
	m := map[string][]int{}
	m["a"] = append(m["a"], 1)
	m["a"] = append(m["a"], 2, 3)
	m["b"] = append(m["b"], a3...)
	m["a"] = append(m["a"])
	m["c"] = append(m["c"])
	fmt.Println(m, len(m))

	i := 5
	try("index", func() { m["x"] = append(m["x"], a3[i]) })
	try("deref", func() { m["y"] = append(m["y"], *nilp) })
	z := 0
	try("divide", func() { m["z"] = append(m["z"], 1/z) })
	try("spread", func() { m["w"] = append(m["w"], a3[:i]...) })
	fmt.Println(len(m))
	m["n"] = append(m["n"], len(m))
	fmt.Println(m["n"])
	var nm map[string][]int
	try("nil map", func() { nm["x"] = append(nm["x"], 1) })
	try("nil map index", func() { nm["x"] = append(nm["x"], a3[i]) })
	set := func(v int) int { m["a"] = []int{9}; return v }
	m["a"] = append(m["a"], set(2))
	del := func(v int) int { delete(m, "b"); return v }
	m["b"] = append(m["b"], del(3))
	fmt.Println(m["a"], m["b"])
	grow := func(v int) int {
		for j := range 100 {
			m[fmt.Sprint("g", j)] = nil
		}
		return v
	}
	m["a"] = append(m["a"], grow(4))
	fmt.Println(m["a"], len(m))

	h := &holder{m: map[string][]int{}}
	for j := range 10 {
		k := fmt.Sprint(j % 3)
		h.m[k] = append(h.m[k], j)
	}
	fmt.Println(h.m)
	sk := map[key][]string{}
	kk := key{1, 2}
	sk[kk] = append(sk[kk], "x")
	sk[key{1, 2}] = append(sk[key{1, 2}], "y")
	fmt.Println(sk)
	fm := map[float64][]int{}
	nan := math.NaN()
	fm[nan] = append(fm[nan], 1)
	fm[nan] = append(fm[nan], 2)
	fmt.Println(len(fm))
	im := map[any][]int{}
	try("unhashable", func() { im[[]int{}] = append(im[[]int{}], set(1)) })
	pm := map[int][]*int{}
	for j := range 1000 {
		x := j
		pm[j%7] = append(pm[j%7], &x)
		if j%100 == 0 {
			runtime.GC()
		}
	}
	s := 0
	for _, v := range pm {
		for _, p := range v {
			s += *p
		}
	}
	fmt.Println(s)
	es := map[int][]struct{}{}
	es[1] = append(es[1], struct{}{}, struct{}{})
	fmt.Println(len(es[1]))
	m2 := map[string][]int{"a": {7}}
	m["q"] = append(m2["a"], 1)
	m["a"] = append(m["a"][:0], 5)
	k := "r"
	m[k] = append(m[k], 1)
	a, b := map[int][]int{}, 0
	a[1], b = append(a[1], 2), 3
	fmt.Println(m["q"], m["a"], m["r"], a, b)
}
