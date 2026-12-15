package main

import (
	"errors"
	"fmt"
	"math"
	"reflect"
)

// Equality of interfaces: nil, values in the data word, the type's function, uncomparable types.

type Node interface{ Pos() int }
type N struct{ p int }
type Big struct {
	a, b, c, d, e int
	s         string
	f         float64
	x         any
}
type V struct{ s string }

func (n *N) Pos() int { return n.p }
func (v V) Pos() int  { return len(v.s) }

func try(name string, f func() bool) {
	defer func() {
		if e := recover(); e != nil {
			fmt.Println(name, "panic:", e)
		}
	}()
	fmt.Println(name, f())
}

func main() {
	n1, n2 := &N{1}, &N{1}
	var a, b Node = n1, n1
	fmt.Println(a == b, a != Node(n2), Node(nil) == Node(nil), a == nil)
	fmt.Println(Node(V{"x"}) == Node(V{"x"}), Node(V{"x"}) == Node(V{"y"}), Node(V{"x"}) == Node(n1))
	vals := []any{nil, 1, 1, int8(1), "s", "s", "t", 1.5, math.NaN(), [3]int{1, 2, 3}, [3]int{1, 2, 3},
		Big{1, 2, 3, 4, 5, "x", 1, nil}, Big{1, 2, 3, 4, 5, "x", 1, nil}, Big{1, 2, 3, 4, 5, "x", 1, 7}, n1, n2, struct{}{}, errors.New("e")}
	for i, x := range vals {
		s := ""
		for _, y := range vals {
			if x == y {
				s += "1"
			} else {
				s += "0"
			}
		}
		fmt.Println(i, s)
	}
	try("slice", func() bool { return any([]int{1}) == any([]int{1}) })
	try("map", func() bool { return any(map[int]int{}) == any(map[int]int{}) })
	try("func in struct", func() bool { return any(Big{x: []int{}}) == any(Big{x: []int{}}) })
	try("differ first", func() bool { return any(Big{a: 1, x: []int{}}) == any(Big{a: 2, x: []int{}}) })
	try("types differ", func() bool { return any([]int{1}) == any(1) })
	m := map[any]int{}
	for _, x := range vals {
		if x != nil {
			if _, ok := x.(float64); ok || true {
				m[x]++
			}
		}
	}
	fmt.Println(len(m), m[1], m["s"], m[Big{1, 2, 3, 4, 5, "x", 1, nil}], m[n1])
	try("map key", func() bool { m[[]int{}] = 1; return true })
	nm := map[Node]int{n1: 1, V{"a"}: 2}
	nm[V{"a"}]++
	fmt.Println(nm[n1], nm[V{"a"}], nm[n2])
	var e1, e2 error = errors.New("x"), errors.New("x")
	fmt.Println(e1 == e2, e1 == e1, reflect.ValueOf(vals[1]).Equal(reflect.ValueOf(vals[2])))
}
