package main

var log string

func f(s string, v int) int { log += s; return v }
func g() (int, int)         { log += "g"; return 1, 2 }
func flush()                { println(log); log = "" }

type T struct{ a, b int }

func (t T) add(x int) int   { return t.a + x }
func (t *T) inc(x int) *T   { t.a += x; return t }

func set(p *int, v int) int { *p = v; return v }

var (
	x1 = y1 + f("x", 1)
	y1 = f("y", 2)
	_  = f("_", 3)
	z1 = func() int { return x1 * 10 }()
)

func main() {
	flush()
	println(x1, y1, z1)
	a := []int{1, 2, 3}
	a[f("i", 0)], a[f("j", 1)] = f("k", 10), f("l", 20)
	flush()
	println(a[0], a[1])
	i := 0
	i, a[i] = 2, 9
	println(i, a[0], a[2])
	a[0], a[1], a[2] = a[2], a[0], a[1]
	println(a[0], a[1], a[2])
	m := map[int]int{}
	m[f("m", 1)] += f("n", 5)
	flush()
	x := 1
	y := x + set(&x, 5) + x
	println(y, x)
	t := T{1, 2}
	println(t.inc(1).inc(2).add(t.a))
	b := f("1", 1) == 1 || f("2", 2) == 2
	c := f("3", 1) == 2 && f("4", 2) == 2
	flush()
	println(b, c)
	p, q := g()
	q, r := g()
	println(p, q, r)
	s := []func() int{}
	for i, j := 0, 10; i < 3; i, j = i+1, j-1 {
		s = append(s, func() int { return i*100 + j })
	}
	println(s[0](), s[1](), s[2]())
	switch f("s", 2) {
	case f("a", 1), f("b", 2), f("c", 3):
	default:
	}
	flush()
	z := [3]int{f("p", 1), 2: f("q", 3)}
	w := z
	w[1] = 7
	println(z[1], w[1], z == w, z != [3]int{1, 0, 3})
	var e1, e2 any = z, [3]int{1, 0, 3}
	println(e1 == e2)
	str := "a"
	str += "b" + str + "c"
	println(str, str[1:3], len(str))
	defer println("deferred", f("d", 1), i)
	i = 100
	func() {
		defer func() { println(recover() != nil) }()
		var np *T
		np.b = f("never", 1)
	}()
	flush()
}
