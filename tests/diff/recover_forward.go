// recover through method values, method expressions and methods promoted from embedded interfaces (design/o4/08, A).

package main

import "fmt"

type T struct{ name string }

func (t T) Rec()   { fmt.Println(t.name, "recovered:", recover()) }
func (t *T) PRec() { fmt.Println(t.name, "recovered:", recover()) }

type I interface{ Rec() }

func a() { defer T{"value"}.Rec(); panic(1) }
func b() { t := &T{"pointer"}; defer t.PRec(); panic(2) }
func c() { f := T{"method value"}.Rec; defer f(); panic(3) }
func d() { defer T.Rec(T{"method expr"}); panic(4) }
func e() { defer (*T).PRec(&T{"ptr method expr"}); panic(5) }
func f() { var i I = T{"iface"}; defer i.Rec(); panic(6) }
func g() { var i I = T{"iface method value"}; m := i.Rec; defer m(); panic(7) }
func h() { m := I.Rec; defer m(T{"iface method expr"}); panic(8) }
func k() { m := T.Rec; defer m(T{"method expr value"}); panic(9) }

func main1() {
	for _, fn := range []func(){a, b, c, d, e, f, g, h, k} {
		func() {
			defer func() {
				if r := recover(); r != nil {
					fmt.Println("  not recovered by the method:", r)
				}
			}()
			fn()
		}()
	}
}

type I2 interface{ M() }
type J2 interface{ M() }
type T2 struct{}

func (T2) M() { println("rec:", recover() != nil) }

type S2 struct{ I2 }

func try2(name string, f func()) {
	defer func() { recover(); }()
	println(name)
	f()
}

func main2() {
	try2("embedded iface via itab", func() { var j J2 = S2{T2{}}; defer j.M(); panic(1) })
	try2("embedded iface method value", func() { s := S2{T2{}}; f := s.M; defer f(); panic(1) })
	try2("S.M expr", func() { m := S2.M; defer m(S2{T2{}}); panic(1) })
	try2("direct s.M()", func() { s := S2{T2{}}; defer s.M(); panic(1) })
	try2("I.M", func() { m := I2.M; defer m(T2{}); panic(1) })
}

func main() { main1(); main2() }
