package main

import (
	"fmt"
	"math"
	"reflect"
)

// Keys of maps and comparisons by descriptors: functions made for the type must agree with the general ones of
// the runtime, which reflection uses.

type mixed struct {
	a uint8
	b int64
	_ int32
	s string
	f float64
}
type pair struct {
	x uint32
	s [2]string
}
type nested struct {
	p pair
	c complex128
	e struct{}
	m [3]int16
}
type many struct{ a, b, c, d, e, f, g, h, i string }
type dyn struct {
	i any
	n int
}

func check[K comparable](name string, k1, k2 K) {
	m := map[K]int{k1: 1}
	m[k2] = 2
	_, ok1 := m[k1]
	_, ok2 := m[k2]
	// Made by reflection, then used by compiled code and the other way round.
	t := reflect.MapOf(reflect.TypeFor[K](), reflect.TypeFor[int]())
	r := reflect.MakeMap(t)
	r.SetMapIndex(reflect.ValueOf(k1), reflect.ValueOf(7))
	rm := r.Interface().(map[K]int)
	_, ok3 := rm[k1]
	v := reflect.ValueOf(m).MapIndex(reflect.ValueOf(k2))
	fmt.Println(name, len(m), ok1, ok2, ok3, v.IsValid(), any(k1) == any(k2), any(k1) == any(k1))
	type box struct {
		k K
		n any
	}
	b := map[box]bool{{k1, 1}: true}
	fmt.Println(b[box{k1, 1}], b[box{k2, 1}], b[box{k1, "1"}])
}

func main() {
	s := fmt.Sprint("ab", 1)
	check("mixed", mixed{1, 2, 3, s, 1.5}, mixed{1, 2, 4, "ab1", 1.5})
	check("mixed", mixed{a: 1, f: math.NaN()}, mixed{a: 1, f: math.NaN()})
	check("mixed", mixed{f: 0}, mixed{f: math.Copysign(0, -1)})
	check("pair", pair{1, [2]string{"a", s}}, pair{1, [2]string{"a", "ab2"}})
	check("nested", nested{p: pair{x: 9}, c: 1 + 2i, m: [3]int16{1, 2, 3}}, nested{p: pair{x: 9}, c: 1 + 2i, m: [3]int16{1, 2, 4}})
	check("many", many{i: "x"}, many{h: "x"})
	check("dyn", dyn{s, 1}, dyn{"ab1", 1})
	check("array", [5]string{"a"}, [5]string{4: "a"})
	check("float", 0.0, math.Copysign(0, -1))
	check("bytes", [3]byte{1, 2, 3}, [3]byte{1, 2, 3})
	check("empty", struct{}{}, struct{}{})
	check("words", [4]int{1, 2, 3, 4}, [4]int{1, 2, 3, 5})
}
