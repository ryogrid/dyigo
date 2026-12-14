package main

import (
	"fmt"
	"sort"
	"time"
)

type Op interface{ Eval(x int) int }
type Add struct{ n int }
type Mul struct{ n int }
type Xor struct{ n int }

func (a *Add) Eval(x int) int { return x + a.n }
func (a *Mul) Eval(x int) int { return x * a.n }
func (a *Xor) Eval(x int) int { return x ^ a.n }

type Single interface{ One(x int) int }
type only struct{ n int }

func (o *only) One(x int) int { return x + o.n }

func sum[T Op](o T, n int) (s int) {
	for i := range n {
		s += o.Eval(i)
	}
	return
}

//go:noinline
func direct(o *Add, n int) (s int) {
	for i := range n {
		s += o.Eval(i) ^ s
	}
	return
}

//go:noinline
func iface(ops []Op, n int) (s int) {
	for i := range n {
		s += ops[i%len(ops)].Eval(i) ^ s
	}
	return
}

//go:noinline
func single(o Single, n int) (s int) {
	for i := range n {
		s += o.One(i) ^ s
	}
	return
}

//go:noinline
func fn(f func(int) int, n int) (s int) {
	for i := range n {
		s += f(i) ^ s
	}
	return
}

var sink int

func main() {
	const n = 300_000_000
	t := func(name string, f func() int) {
		best := time.Hour
		for range 3 {
			s := time.Now()
			sink += f()
			best = min(best, time.Since(s))
		}
		fmt.Printf("%-28s %.2f ns\n", name, float64(best.Nanoseconds())/n)
	}
	a := &Add{3}
	t("direct (inlined)", func() int { return direct(a, n) })
	t("interface, 1 implementation", func() int { return single(&only{3}, n) })
	t("interface, same type", func() int { return iface([]Op{a}, n) })
	t("interface, 3 types in turn", func() int { return iface([]Op{a, &Mul{3}, &Xor{5}}, n) })
	t("function value", func() int { return fn(func(x int) int { return x + a.n }, n) })
	t("generic [T Op]", func() int { return sum(a, n) })
	x := make([]int, 3_000_000)
	t("sort.Sort (per 100 elements)", func() int {
		for i := range x {
			x[i] = (i * 7919) % 1000003
		}
		sort.Sort(sort.IntSlice(x))
		return x[0]
	})
}
