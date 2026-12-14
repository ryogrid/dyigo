// Small structs in registers, and numbers made of bytes.
package main

import (
	"encoding/binary"
	"fmt"
	"reflect"
)

type ID struct {
	off  uint16
	flag uint8
	n    int16
}
type Mixed struct {
	a, b float32
	c    bool
	d    complex64
}
type Pad struct {
	x int64
	y uint8
	_ struct{}
}
type Two struct {
	s    string
	i, j int16
	k    uint32
}
type Arr [6]uint8
type Nested struct {
	p struct{ q, r uint8 }
	a [2]uint16
	b ID
}

//go:noinline
func id(x int) (ID, error) {
	if x < 0 {
		return ID{}, fmt.Errorf("id %d", x)
	}
	return ID{uint16(x), uint8(x >> 3), int16(-x)}, nil
}

//go:noinline
func mixed(m Mixed, f float32) (Mixed, bool) { m.a += f; m.d *= complex(f, 1); return m, !m.c }

//go:noinline
func pad(p Pad) Pad { p.y++; return p }

//go:noinline
func two(t Two, i ID, a Arr, n Nested) (Two, Nested, Arr) {
	t.j += i.n
	a[i.flag%6] = 9
	n.a[1] ^= uint16(a[0])
	n.b = i
	return t, n, a
}

type I interface {
	two(ID, Arr) (Nested, Pad)
}

func (n Nested) two(i ID, a Arr) (Nested, Pad) { n.b.off += i.off; return n, Pad{y: a[5]} }

//go:noinline
func le(b []byte, i int) (uint16, uint32, uint64, int32, int64) {
	return uint16(b[i]) | uint16(b[i+1])<<8, uint32(b[i+1]) | uint32(b[i+2])<<8 | uint32(b[i+3])<<16 | uint32(b[i+4])<<24,
		binary.LittleEndian.Uint64(b[i:]), int32(b[2])<<24 | int32(b[1])<<16 + int32(b[3]) ^ int32(b[0])<<8, int64(b[0]) | int64(b[1])<<8
}

//go:noinline
func be(b string, i int) (uint16, uint32, uint64) {
	return uint16(b[i+1]) | uint16(b[i])<<8, uint32(b[i+3]) | uint32(b[i+2])<<8 | uint32(b[i+1])<<16 | uint32(b[i])<<24,
		uint64(b[7]) | uint64(b[6])<<8 | uint64(b[5])<<16 | uint64(b[4])<<24 | uint64(b[3])<<32 | uint64(b[2])<<40 | uint64(b[1])<<48 | uint64(b[0])<<56
}

//go:noinline
func odd(b []byte, i int) (uint32, uint32, uint16, uint64) {
	return uint32(b[0]) | uint32(b[1])<<8 | uint32(b[1])<<16 | uint32(b[3])<<24, uint32(b[0]) | uint32(b[1])<<8 | uint32(b[2])<<16,
		uint16(b[0])<<4 | uint16(b[1])<<12, uint64(b[4])<<32 | uint64(b[5])<<40
}

func try(f func()) {
	defer func() { fmt.Println(recover()) }()
	f()
}

func main() {
	for _, x := range []int{0, 5, 1000, -1} {
		fmt.Println(id(x))
	}
	fmt.Println(mixed(Mixed{1, 2, true, 3i}, 4))
	fmt.Println(pad(Pad{7, 255, struct{}{}}))
	i, _ := id(77)
	n := Nested{p: struct{ q, r uint8 }{1, 2}, a: [2]uint16{3, 4}}
	fmt.Println(two(Two{"s", 1, 2, 3}, i, Arr{1, 2, 3, 4, 5, 6}, n))
	var v I = n
	fmt.Println(v.two(i, Arr{5: 8}))
	fmt.Println(reflect.ValueOf(two).Call([]reflect.Value{reflect.ValueOf(Two{k: 9}), reflect.ValueOf(i), reflect.ValueOf(Arr{}), reflect.ValueOf(n)})[1])
	f := reflect.MakeFunc(reflect.TypeOf(pad), func(a []reflect.Value) []reflect.Value { return a }).Interface().(func(Pad) Pad)
	fmt.Println(f(Pad{x: 3, y: 4}))
	go func(i ID, a Arr) { fmt.Println(i, a); close(done) }(i, Arr{1})
	<-done
	b := []byte{0x81, 2, 3, 0x84, 5, 6, 7, 0x88, 9, 10, 11}
	fmt.Println(le(b, 1))
	fmt.Println(be(string(b), 2))
	fmt.Println(odd(b, 0))
	try(func() { le(b, 4) })
	try(func() { be("abc", 2) })
	try(func() { le(b, -1) })
	try(func() { odd(b[:2], 0) })
}

var done = make(chan bool)
