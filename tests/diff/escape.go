// Stack allocation: lifetimes across iterations, calls, panics and goroutines, and the number of
// allocations where it does not depend on inlining.
package main

import (
	"fmt"
	"runtime"
	"strings"
	"sync"
	"testing"
)

type T struct {
	a, b int
	p    *int
}

type I interface{ M(*int) int }

func (t T) M(p *int) int   { return t.a + *p }
func (t *T) N() *int       { return &t.b }
func (t *T) Self() *T      { return t }
func second(a, b *int) *int { return b }

//go:noinline
func keep(p **int, q *int) { *p = q }

//go:noinline
func call(f func(int) int) int { return f(3) }

//go:noinline
func churn(n int) int {
	var a [64]int
	for i := range a {
		a[i] = n
	}
	if n > 0 {
		return churn(n-1) + a[n]
	}
	return a[0]
}

func loops() {
	var ps []*int
	for i := 0; i < 3; i++ {
		ps = append(ps, &i)
	}
	var last *int
	for i := range 3 {
		x := i * 10
		if last != nil {
			print(*last, " ")
		}
		last = &x
	}
	churn(10)
	println(*ps[0], *ps[1], *ps[2], *last)

	// Carried from one iteration to the next.
	for i, p := 0, (*int)(nil); i < 4; i++ {
		if p != nil {
			print(*p, " ")
		}
		p = &i
	}
	println()

	var list *T
	n := 0
again:
	t := &T{a: n}
	if list != nil {
		t.b = list.a + 1
		t.p = &list.a
	}
	list = t
	n++
	if n < 4 {
		goto again
	}
	churn(10)
	println(list.a, list.b, *list.p)

	var bufs [][]byte
	for i := range 3 {
		b := make([]byte, 2)
		b[0] = byte('a' + i)
		bufs = append(bufs, b)
	}
	println(string(bufs[0][:1]), string(bufs[1][:1]), string(bufs[2][:1]))
}

func results() {
	t := T{a: 1, b: 2}
	p := t.N()
	*p = 5
	t.Self().a = 6
	x, y := 1, 2
	q := second(&x, &y)
	*q = 9
	var r *int
	func() {
		z := 7
		keep(&r, &z)
	}()
	churn(10)
	println(t.a, t.b, x, y, *r)
}

func deferred() (r int, err error) {
	x := 1
	defer func() {
		x++
		r = x
		if e := recover(); e != nil {
			err = e.(error)
		}
	}()
	for i := range 3 {
		defer func() { x += i }()
	}
	x = 40
	var t *T
	println(t.a)
	return 5, nil
}

func closures() {
	n := 10
	add := func(x int) int { n++; return x + n }
	println(call(add), call(add), n)
	m := 1
	m = 2
	get := func() int { return m } // by value
	println(get())
	k := 1
	see := func() int { return k }
	k = 3
	println(see())
	var fs []func() int
	for i := range 3 {
		fs = append(fs, func() int { i *= 2; return i })
	}
	println(fs[1](), fs[1](), fs[2]())
	area := T{a: 4}.M
	println(area(&m))
}

func goroutines() {
	var wg sync.WaitGroup
	var mu sync.Mutex
	sum := 0
	for i := range 10 {
		wg.Add(1)
		v := [4]int{i}
		go func() {
			defer wg.Done()
			runtime.Gosched()
			mu.Lock()
			sum += v[0]
			mu.Unlock()
		}()
	}
	wg.Wait()
	c := make(chan *int, 1)
	func() {
		x := 3
		c <- &x
	}()
	churn(10)
	println(sum, *<-c)
}

func temporaries(s string) {
	// Results of concatenations and conversions that may be in buffers on the stack.
	var all []string
	empty := strings.Repeat("x", len(s)-len(s))
	for i := range 3 {
		b := []byte(s)
		b[0] = byte('0' + i)
		t := string(b) + empty
		all = append(all, t)
		if string(b) == "1bc" {
			print("one ")
		}
	}
	churn(10)
	fmt.Println(all)
	m := map[string]int{"abc": 1}
	b := []byte(s)
	fmt.Println(m[string(b)], len([]rune(s)), []byte(s)[1])
	for i, c := range []byte(s) {
		b[i] = c + 1
	}
	fmt.Println(s, string(b))
}

func maps() {
	m := map[int]string{}
	for i := range 30 {
		m[i] = fmt.Sprint(i)
	}
	n := 0
	for k, v := range m {
		if fmt.Sprint(k) == v {
			n++
		}
	}
	small := map[string]*int{"a": &n}
	for _, p := range small {
		*p++
	}
	clear(small)
	fmt.Println(len(m), n, len(small))
	c := map[int]int{}
	z := 0
	func() {
		defer func() { fmt.Println(recover(), len(c)) }()
		c[1] /= z
	}()
}

func slices(n int) {
	s := make([]int, n)
	s = append(s, 1, 2, 3)
	var t []int
	for i := range 6 {
		t = append(t, i)
	}
	u := make([]int, 2, 4)
	u = append(u, 1)
	fmt.Println(len(s), t, cap(u), u)
	s = append(s[:2], make([]int, n)...)
	s = append(s, make([]int, 5*n)...)
	fmt.Println(s, append([]int(nil), make([]int, 0)...) == nil)
	func() {
		defer func() { fmt.Println(recover()) }()
		s = append(s, make([]int, -n)...)
	}()
	defer func() { fmt.Println(recover()) }()
	_ = make([]int, n, n-1)
}

var sink any

func allocations() {
	show := func(name string, f func()) { fmt.Println(name, testing.AllocsPerRun(100, f)) }
	s := "a string of some length, more than 32"
	b := []byte(s)
	x := 1000
	m := map[string]int{s: 1}
	show("new", func() { t := &T{a: x}; t.b++ })
	show("closure", func() { n := 0; call(func(i int) int { n += i; return n }) })
	show("defer", func() { defer func() { recover() }() })
	show("variable", func() { var p *int; y := x; p = &y; *p++ })
	show("small slice", func() { s := make([]int, 10); s[x%10]++ })
	show("large slice", func() { s := make([]int, 10000); s[x%10]++ })
	show("escape", func() { sink = &T{} })
	show("map", func() { m := map[int]int{1: 2}; m[3] = 4 })
	show("lookup", func() { x += m[string(b)] })
	show("compare", func() { if string(b) != s { x++ } })
	show("range bytes", func() { for _, c := range []byte(s) { x += int(c) } })
	show("small int", func() { sink = x - x })
	show("constant", func() { sink = 123456 })
	show("boxed", func() { sink = x })
	show("short concat", func() { if s[:3]+s[4:5] == "a ss" { x++ } })
	show("append", func() { var l []int32; for i := range int32(8) { l = append(l, i) }; x += len(l) })
}

func main() {
	loops()
	results()
	r, err := deferred()
	println(r, err.Error())
	closures()
	goroutines()
	temporaries("abc")
	maps()
	slices(3)
	allocations()
}
