// Structs around the limits for registers: as parameters, results, literals, keys and elements.
package main

import (
	"fmt"
	"reflect"
	"unsafe"
)

type A struct {
	a uint8
	b int16
	c float32
	d bool
	e uint32
	f int64
}
type B struct {
	x struct{ p, q uint8 }
	y int32
	s string
	z []byte
	w complex64
	v [3]uint8
	u float32
}
type C struct {
	a [2]A
	b *B
	c any
	_ int8
	d uint16
}

//go:noinline
func mkA(i int) A { return A{d: i%2 == 0, a: uint8(i), c: float32(i) / 3, b: int16(-i), e: uint32(i) << 20, f: int64(i) * 1e12} }

//go:noinline
func mkB(i int) (b B, n int, err error) {
	if i < 0 {
		return B{}, i, fmt.Errorf("negative")
	}
	b = B{u: 1.5, x: struct{ p, q uint8 }{uint8(i), 2}, y: int32(-i), s: fmt.Sprint(i), z: []byte{1, byte(i)}, w: complex(1, float32(i)), v: [3]uint8{7, uint8(i), 9}}
	return b, i + 1, nil
}

//go:noinline
func mkC(i int, a A) C {
	b, _, _ := mkB(i)
	return C{a: [2]A{1: a}, b: &b, c: a, d: uint16(i)}
}

func (a A) sum() int64 { return int64(a.a) + int64(a.b) + int64(a.e) + a.f }

//go:noinline
func (b B) change(a A, c C) (B, A, C) {
	b.s += "!"
	b.x.q++
	a.f++
	c.a[0] = a
	a.a = 99
	return b, a, c
}

type changer interface{ change(A, C) (B, A, C) }

//go:noinline
func swap(a, b A) (A, A) { return b, a }

//go:noinline
func gen[T any](x T, f func(T) T) (T, T) { return f(x), x }

func deferred(i int) (c C) {
	a := mkA(i)
	defer func() {
		recover()
		c.a[1] = a
		c.d++
	}()
	c = mkC(i, a)
	a.a++
	var m map[int]int
	m[i] = 1
	return C{}
}

func show(c C) { fmt.Println(c.a, *c.b, c.c, c.d) }

func main() {
	for _, i := range []int{0, 1, 5, 200} {
		a := mkA(i)
		b, n, err := mkB(i)
		c := mkC(i, a)
		fmt.Println(a, a.sum(), b, n, err)
		show(c)
		var ch changer = b
		b2, a2, c2 := ch.change(a, c)
		fmt.Println(b2, a2, a, b.s)
		show(c2)
		a, a2 = swap(a, a2)
		fmt.Println(a, a2, a == a2, a == A(a), c.a[1] == c2.a[1])
		f := b.change
		_, a3, _ := f(a, c)
		fmt.Println(a3)
		x, y := gen(a, func(a A) A { a.b *= 2; return a })
		fmt.Println(x, y)
		show(deferred(i))
		m := map[A]C{a: c, a2: c2}
		a.a++
		show(m[a2])
		fmt.Println(len(m), m[a].b == nil)
		list := []A{a, a2, {f: 1}, mkA(3)}
		for j := range list {
			list[j], list[len(list)-1-j] = list[len(list)-1-j], list[j]
		}
		fmt.Println(list)
		cc := make(chan C, 1)
		cc <- c
		show(<-cc)
		r := reflect.ValueOf(changer.change).Call([]reflect.Value{reflect.ValueOf(ch), reflect.ValueOf(a), reflect.ValueOf(c)})
		fmt.Println(r[0], r[1])
		g := reflect.MakeFunc(reflect.TypeOf(swap), func(v []reflect.Value) []reflect.Value { return v }).Interface().(func(A, A) (A, A))
		fmt.Println(g(a, a2))
	}
	_, _, err := mkB(-1)
	fmt.Println(err, unsafe.Sizeof(A{}), unsafe.Sizeof(B{}), unsafe.Sizeof(C{}))
	bytes := [13]byte{0: mkA(3).a, 3: 4, 7: mkA(8).a, 8: 1, 12: 13}
	fmt.Println(bytes, struct {
		a uint8
		b uint32
	}{uint8(len(bytes)), 7})
}
