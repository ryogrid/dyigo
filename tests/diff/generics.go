package main

type Number interface {
	~int | ~int64 | ~float64
}

func Sum[T Number](xs ...T) (s T) {
	for _, x := range xs {
		s += x
	}
	return s
}

func Map[T, U any](xs []T, f func(T) U) []U {
	r := make([]U, 0, len(xs))
	for _, x := range xs {
		r = append(r, f(x))
	}
	return r
}

type List[T any] struct {
	head *node[T]
	n    int
}
type node[T any] struct {
	v    T
	next *node[T]
}

func (l *List[T]) Push(v T) { l.head = &node[T]{v, l.head}; l.n++ }
func (l *List[T]) All() func(func(int, T) bool) {
	return func(yield func(int, T) bool) {
		i := 0
		for n := l.head; n != nil; n = n.next {
			if !yield(i, n.v) {
				return
			}
			i++
		}
	}
}

// Generic method, Go 1.27.
func (l *List[T]) Fold[A any](a A, f func(A, T) A) A {
	for _, v := range l.All() {
		a = f(a, v)
	}
	return a
}

type Stringer interface{ String() string }
type ID int

func (i ID) String() string { return "id" + string(rune('0'+int(i))) }

func Join[S Stringer](xs []S) string {
	r := ""
	for _, x := range xs {
		r += x.String()
	}
	return r
}

type Set[K comparable] map[K]struct{}

func (s Set[K]) Add(k K) bool {
	_, ok := s[k]
	s[k] = struct{}{}
	return !ok
}

func Ptr[T any, P interface {
	*T
	Set(int)
}](n int) T {
	var t T
	P(&t).Set(n)
	return t
}

type Cell struct{ n int }

func (c *Cell) Set(n int) { c.n = n }

type Tree[T interface{ Less(T) bool }] struct {
	l, r *Tree[T]
	v    T
}
type Int int

func (a Int) Less(b Int) bool { return a < b }
func (t *Tree[T]) Insert(v T) *Tree[T] {
	if t == nil {
		return &Tree[T]{v: v}
	}
	if v.Less(t.v) {
		t.l = t.l.Insert(v)
	} else {
		t.r = t.r.Insert(v)
	}
	return t
}
func (t *Tree[T]) Walk(f func(T)) {
	if t != nil {
		t.l.Walk(f)
		f(t.v)
		t.r.Walk(f)
	}
}

func kind[T any](x T) string {
	switch any(x).(type) {
	case int:
		return "int"
	case []T:
		return "slice of T"
	case string:
		return "string"
	}
	return "other"
}

func local[T any](x T) any {
	type L struct{ x T }
	return L{x}
}

type Pair[A, B any] struct {
	A A
	B B
}
type Alias[T any] = Pair[T, T]

type Base struct{ X, Y int }
type Derived struct {
	Base
	Z int
}

func main() {
	println(Sum(1, 2, 3), Sum(1.5, 2), Sum[ID2](4, 5))
	ss := Map([]int{1, 2, 3}, func(i int) string { return string(rune('a' + i)) })
	println(len(ss), ss[0]+ss[1]+ss[2])
	var l List[string]
	l.Push("x")
	l.Push("yy")
	l.Push("zzz")
	println(l.n, l.Fold(0, func(a int, s string) int { return a*10 + len(s) }))
	println(l.Fold("", func(a string, s string) string { return a + s }))
	println(Join([]ID{1, 2, 3}))
	s := Set[string]{}
	println(s.Add("a"), s.Add("a"), len(s))
	println(Ptr[Cell](7).n)
	var t *Tree[Int]
	for _, v := range []Int{5, 2, 8, 1, 9} {
		t = t.Insert(v)
	}
	t.Walk(func(i Int) { print(i, " ") })
	println()
	println(kind(1), kind("s"), kind(2.5), kind([]int{}))
	println(local(1) == local(1), local(1) == local(int8(1)), local("a") == local("a"))
	p := Alias[int]{1, 2}
	println(p.A+p.B, Pair[string, int]{"q", 3}.A)
	f := Sum[float64]
	println(f(0.5, 0.25))
	g := (*List[string]).Push
	g(&l, "w")
	println(l.n)
	d := Derived{X: 1, Z: 3} // promoted field as key, Go 1.27
	println(d.X, d.Y, d.Z)
	q := new(42)
	println(*q, min(3, *q), max("a", "b"))
}

type ID2 int
