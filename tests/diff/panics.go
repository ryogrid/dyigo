package main

func try(name string, f func()) {
	defer func() {
		r := recover()
		if e, ok := r.(error); ok {
			println(name, "error:", e.Error())
		} else if s, ok := r.(string); ok {
			println(name, "string:", s)
		} else {
			println(name, "other", r == nil)
		}
	}()
	f()
}

func mayPanic(b bool) {
	if b {
		panic("boom")
	}
}

func named() (r int) {
	defer func() { recover() }()
	r = 5
	mayPanic(true)
	r = 6
	return r
}

func unnamed() int {
	defer func() { recover() }()
	defer func() { panic("in defer") }()
	return 5
}

func modify() (r int) {
	defer func() { r *= 2 }()
	return 21
}

func helper() any { return recover() }

func notDirect() (s string) {
	defer func() {
		if recover() != nil {
			s = "outer recovered"
		}
	}()
	func() {
		defer func() {
			if helper() != nil {
				s = "wrong"
			}
		}()
		panic(1)
	}()
	return "unreachable"
}

type T struct{ p *int }

func (t T) Rec()  { println("method", recover() != nil) }
func (t *T) PRec() { println("pmethod", recover() != nil) }

type I interface{ Rec() }

func viaIface() { var i I = T{}; defer i.Rec(); panic(1) }
func viaPtr()   { var i I = &T{}; defer i.Rec(); panic(1) }
func viaMeth()  { t := &T{}; defer t.PRec(); panic(1) }

func main() {
	var m map[string]int
	var p *T
	a := []int{1, 2, 3}
	i := 5
	zero := 0
	var e any = "str"
	var nilf func()
	try("index", func() { println(a[i]) })
	try("slice", func() { println(len(a[i:])) })
	try("slice2", func() { println(len(a[:i])) })
	try("nilmap", func() { m["x"] = 1 })
	try("nilptr", func() { _ = *p })
	try("nilfield", func() { println(p.p) })
	try("div", func() { println(1 / zero) })
	try("assert", func() { println(e.(int)) })
	try("assert2", func() { println(e.(I)) })
	try("nilfunc", func() { nilf() })
	try("shift", func() { println(1 << (zero - 1)) })
	try("uncomparable", func() { var x, y any = a, a; println(x == y) })
	try("string", func() { panic("s") })
	try("none", func() {})
	try("closed", func() { c := make(chan int); close(c); close(c) })
	try("repanic", func() {
		defer func() { panic(recover().(string) + "!") }()
		panic("first")
	})
	println(named(), unnamed(), modify(), notDirect())
	viaIface()
	viaPtr()
	viaMeth()
	for i := 0; i < 3; i++ {
		defer println("deferred", i)
	}
}
