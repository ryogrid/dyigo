// Calls through reflection, and what it sees of types.
package main

import (
	"fmt"
	"reflect"
)

type T struct{ a, b int }

func (t T) Add(x int8, s string) (int, string, error) { return t.a + t.b + int(x), s + "!", nil }
func (t *T) Set(a int)                                { t.a = a }

type Big [40]int64

func big(b Big, x struct{}, f float32) (Big, bool, struct{}) { b[3] += int64(f); return b, true, x }
func vari(f string, a ...any) string                         { return fmt.Sprintf(f, a...) }

type I interface {
	Add(int8, string) (int, string, error)
}
type Huge [1 << 18]int64

func huge(h Huge) (Huge, int) { h[7]++; return h, 5 }

func rec() { fmt.Println("rec", recover()) }
func try(f func()) {
	defer func() { fmt.Println("outer", recover()) }()
	f()
}

type M struct{}

func (M) Rec() { fmt.Println("M.Rec", recover()) }

// Interfaces hold these directly, like pointers.
type Wrap struct {
	_ struct{}
	p [1]*int
}

func (w Wrap) Get() int    { return *w.p[0] }
func (w *Wrap) Set(p *int) { w.p[0] = p }

type Getter interface{ Get() int }

var seven = 7
var static any = Wrap{p: [1]*int{&seven}}

type Blank struct{ a, _, c int }

func direct() {
	eight := 8
	w := Wrap{p: [1]*int{&eight}}
	var g Getter = w
	fmt.Println(g.Get(), static.(Getter).Get(), static.(Wrap).Get(), static == any(w), any(w) == any(g))
	fmt.Println(reflect.ValueOf(w).Method(0).Call(nil)[0], reflect.ValueOf(&w).MethodByName("Get").Interface().(func() int)())
	fmt.Println(reflect.Zero(reflect.TypeOf(w)).Interface() == any(Wrap{}))
	func() {
		defer func() { fmt.Println(recover()) }()
		defer g.Get()
		Wrap{}.Get()
	}()
	fmt.Println(Blank{1, *w.p[0], 3}, reflect.ValueOf(Blank{1, 2, 3}).Field(1).Int())
	f := reflect.TypeOf(w).Method(0).Func
	fmt.Println(f.Pointer() == reflect.ValueOf(Wrap.Get).Pointer(), f.Type())
}

type Pair[A, B any] struct {
	a A
	b B
}

func names[T any]() {
	type L struct{ x T }
	type G = Pair[L, interface{ m(T) }]
	fmt.Println(reflect.TypeOf(L{}), reflect.TypeOf(G{}), reflect.TypeOf((*G)(nil)).Elem().Name())
}

type Embeds struct{ *T }

// Functions that take and return values of all kinds through the frames.
func kinds(a bool, b int16, c complex64, d [3]uint8, e struct{}, f func() int, g map[string]int, h []string, i error) (struct{}, uint8, complex128, [0]int, error, []string, bool) {
	return e, d[1] + uint8(b), complex128(c), [0]int{}, i, append(h, fmt.Sprint(f(), g["k"])), !a
}

func values() {
	args := []reflect.Value{}
	for _, x := range []any{true, int16(5), complex64(1 + 2i), [3]uint8{1, 2, 3}, struct{}{}, func() int { return 9 }, map[string]int{"k": 4}, []string{"h"}} {
		args = append(args, reflect.ValueOf(x))
	}
	args = append(args, reflect.Zero(reflect.TypeFor[error]()))
	fv := reflect.ValueOf(kinds)
	show := func(out []reflect.Value) {
		for _, v := range out {
			fmt.Print(v.Interface(), " ")
		}
		fmt.Println()
	}
	show(fv.Call(args))
	// Through a stub and a wrapper.
	mk := reflect.MakeFunc(fv.Type(), func(in []reflect.Value) []reflect.Value { return fv.Call(in) })
	show(mk.Call(args))
}

func main() {
	direct()
	names[int]()
	names[map[string]T]()
	values()
	fmt.Println(reflect.ValueOf(Embeds{&T{3, 4}}).MethodByName("Add").Call([]reflect.Value{reflect.ValueOf(int8(1)), reflect.ValueOf("e")})[0].Int())
	t := &T{1, 2}
	v := reflect.ValueOf(t)
	fmt.Println(v.Method(0).Call([]reflect.Value{reflect.ValueOf(int8(4)), reflect.ValueOf("x")}))
	v.MethodByName("Set").Call([]reflect.Value{reflect.ValueOf(100)})
	fmt.Println(*t, v.Type().Method(0).Name)
	fmt.Println(v.Type().Method(0).Func.Call([]reflect.Value{v, reflect.ValueOf(int8(4)), reflect.ValueOf("x")}))
	fmt.Println(v.Elem().Type().Method(0).Func.Call([]reflect.Value{v.Elem(), reflect.ValueOf(int8(4)), reflect.ValueOf("x")}))
	fmt.Println(v.Elem().Type().Method(0).Func.Interface().(func(T, int8, string) (int, string, error))(T{5, 6}, 1, "z"))
	f := v.Method(0).Interface().(func(int8, string) (int, string, error))
	fmt.Println(f(3, "q"))
	var i I = t
	fmt.Println(reflect.ValueOf(&i).Elem().Method(0).Call([]reflect.Value{reflect.ValueOf(int8(4)), reflect.ValueOf("x")}))
	r := reflect.ValueOf(big).Call([]reflect.Value{reflect.ValueOf(Big{1, 2, 3, 4}), reflect.ValueOf(struct{}{}), reflect.ValueOf(float32(2.5))})
	fmt.Println(r[0].Interface().(Big)[3], r[1])
	fmt.Println(reflect.ValueOf(vari).Call([]reflect.Value{reflect.ValueOf("%d-%v"), reflect.ValueOf(1), reflect.ValueOf("k")})[0])
	var h Huge
	r = reflect.ValueOf(huge).Call([]reflect.Value{reflect.ValueOf(h)})
	fmt.Println(r[0].Index(7), r[1])
	mk := reflect.MakeFunc(reflect.TypeOf(big), func(a []reflect.Value) []reflect.Value {
		b := a[0].Interface().(Big)
		b[0] = int64(a[2].Float() * 10)
		return []reflect.Value{reflect.ValueOf(b), reflect.ValueOf(true), a[1]}
	}).Interface().(func(Big, struct{}, float32) (Big, bool, struct{}))
	b, ok, _ := mk(Big{9, 8}, struct{}{}, 1.5)
	fmt.Println(b[0], b[1], ok)
	hh, n := reflect.MakeFunc(reflect.TypeOf(huge), func(a []reflect.Value) []reflect.Value { return []reflect.Value{a[0], reflect.ValueOf(77)} }).Interface().(func(Huge) (Huge, int))(h)
	fmt.Println(hh[7], n)
	// unknown signature
	ft := reflect.FuncOf([]reflect.Type{reflect.TypeOf(uint16(0)), reflect.TypeOf("")}, []reflect.Type{reflect.TypeOf([]string{})}, false)
	mf := reflect.MakeFunc(ft, func(a []reflect.Value) []reflect.Value {
		return []reflect.Value{reflect.ValueOf([]string{fmt.Sprint(a[0]), a[1].String()})}
	})
	fmt.Println(mf.Call([]reflect.Value{reflect.ValueOf(uint16(7)), reflect.ValueOf("yy")}))
	try(func() { defer reflect.ValueOf(rec).Call(nil); panic(1) })
	try(func() { defer reflect.ValueOf(M{}).Method(0).Call(nil); panic(2) })
	try(func() { defer reflect.ValueOf(&M{}).Method(0).Interface().(func())(); panic(3) })
	try(func() {
		defer reflect.MakeFunc(reflect.TypeOf(rec), func([]reflect.Value) []reflect.Value { fmt.Println("mk", recover()); return nil }).Interface().(func())()
		panic(4)
	})
	try(func() { defer func() { reflect.ValueOf(rec).Call(nil) }(); panic(5) })
	try(func() { defer reflect.TypeOf(M{}).Method(0).Func.Call([]reflect.Value{reflect.ValueOf(M{})}); panic(6) })
	try(func() { reflect.ValueOf((func())(nil)).Call(nil) })
}
