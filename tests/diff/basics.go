package main

type Shape interface {
	Area() float64
	Name() string
}
type Rect struct{ w, h float64 }
type Circle struct{ r float64 }

func (r Rect) Area() float64     { return r.w * r.h }
func (r Rect) Name() string      { return "rect" }
func (c *Circle) Area() float64  { return 3 * c.r * c.r }
func (c *Circle) Name() string   { return "circle" }

type Named struct {
	Shape
	label string
}

func fib(n int) int {
	if n < 2 {
		return n
	}
	return fib(n-1) + fib(n-2)
}

func divmod(a, b int) (q, r int) {
	q = a / b
	r = a % b
	return
}

func sum(xs ...int) (t int) {
	for _, x := range xs {
		t += x
	}
	return
}

const (
	A = iota * 10
	B
	C
)

var order = first() + 1

func first() int { return second * 2 }

var second = 21

func main() {
	println("hello, 世界", fib(20), order)
	q, r := divmod(-17, 5)
	println(q, r, A, B, C, sum(), sum(1, 2, 3), sum([]int{4, 5}...))
	for _, s := range []Shape{Rect{2, 3}, &Circle{2}, Named{Rect{1, 1}, "n"}} {
		println(s.Name(), s.Area())
	}
	m := map[string]int{"a": 1, "b": 2}
	m["c"] += 3
	delete(m, "a")
	v, ok := m["a"]
	println(len(m), m["b"], m["c"], v, ok)
	n := 0
	for k, v := range m {
		n += v * len(k)
	}
	println(n)
	var fs []func() int
	for i := 0; i < 3; i++ {
		fs = append(fs, func() int { i *= 10; return i })
	}
	for _, f := range fs {
		println(f(), f())
	}
	for i, r := range "aé\xff世" {
		println(i, r)
	}
	s := []int{1, 2, 3, 4, 5}
	t := s[1:3:4]
	t = append(t, 99)
	t = append(t, 100)
	t[0] = -1
	println(len(t), cap(t), s[1], s[3])
	var x interface{} = 3.5
	switch y := x.(type) {
	case int:
		println("int", y)
	case float64, float32:
		println("float")
	}
	if _, ok := x.(Shape); !ok {
		println("not a shape")
	}
	var u8 uint8 = 250
	u8 += 10
	var i32 int32 = -1 << 31
	println(u8, i32/-1, -7>>1, 1<<u8, uint32(1)<<(u8*10))
	bs := []byte("xyz")
	bs[1] = 'Y'
	println(string(bs), string(rune(0x4e16)), "a"+"b" < "b", min(3, 1, 2), max(2.5, 1))
	type P struct {
		a int
		b string
	}
	println(P{1, "x"} == P{1, "x"}, P{1, "x"} == P{1, "y"}, x == 3.5)
outer:
	for i := range 4 {
		for j := 0; ; j++ {
			if j == 2 {
				continue outer
			}
			if i == 2 {
				break outer
			}
			println(i, j)
		}
	}
	var big [100]int
	copy2 := big
	copy2[7] = 7
	println(big[7], copy2[7], len(big))
	f := Rect.Area
	g := Rect{5, 6}.Area
	println(f(Rect{1, 2}), g())
}
