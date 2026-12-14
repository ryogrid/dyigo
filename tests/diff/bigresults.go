package main

import ("fmt"; "reflect")

type B struct { a [3000]byte; p *int; x int }
type I interface { m(B) (B, error) }
type T int
func (t T) m(b B) (B, error) { b.x += int(t); b.a[2999] = 7; return b, nil }
func one(x int) B { var b B; b.x = x; b.p = &x; return b }
func two(x int) (r B, n int) { defer func() { recover(); r.x++; n++ }(); r = one(x); n = 1; panic(1) }
type C struct { B; y int }
func (c C) get() B { return c.B }
func main() {
	b := one(4)
	c := b
	b.x = 5; b.a[0] = 1
	fmt.Println(b.x, *b.p, c.x, c.a[0])
	r, n := two(8)
	fmt.Println(r.x, *r.p, n)
	var i I = T(3)
	d, err := i.m(b)
	fmt.Println(d.x, d.a[2999], d.a[0], b.x, b.a[2999], err)
	f := i.m
	d, _ = f(d)
	fmt.Println(d.x)
	go func() { one(1) }()
	defer one(2)
	out := reflect.ValueOf(T(2)).MethodByName("M")
	fmt.Println(out.IsValid())
	out2 := reflect.ValueOf(one).Call([]reflect.Value{reflect.ValueOf(9)})
	fmt.Println(out2[0].Interface().(B).x)
	mf := reflect.MakeFunc(reflect.TypeOf(one), func(a []reflect.Value) []reflect.Value { b.x = int(a[0].Int()) * 2; return []reflect.Value{reflect.ValueOf(b)} }).Interface().(func(int) B)
	fmt.Println(mf(21).x, mf(1).a[0])
	fmt.Println(C{b, 1}.get().x, [2]B{one(1), one(2)}[1].x)
}
