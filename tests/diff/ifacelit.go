package main

import (
	"fmt"
	"runtime"
)

// Literals of constants converted to interfaces point at read-only data.

type P struct{ X, Y int }
type Code struct {
	N    int
	Name string
}

func (c Code) Error() string { return fmt.Sprint("code ", c.N, " ", c.Name) }

type Big [100]int64
type Empty struct{}
type Fn struct{ f func() int }
type Named P

func one() int { return 1 }

//go:noinline
func conv(i int) (any, error, any, any, any, any) {
	var e error = Code{42, "x"}
	return P{1, 2}, e, Big{1, 2, 99: 3}, P{}, Named(P{3, 4}), [3]string{"a", "", "c"}
}

//go:noinline
func notConst(i int) any { return P{i, 2} }

func main() {
	a, e, b, z, n, s := conv(1)
	fmt.Println(a, e, b.(Big)[99], z, n, s)
	fmt.Println(a == any(P{1, 2}), a == notConst(1), z == any(P{}), e == error(Code{42, "x"}))
	m := map[any]int{P{1, 2}: 1, Code{1, "a"}: 2}
	m[P{1, 2}]++
	fmt.Println(m[a], len(m))
	var fv any = Fn{one}
	fmt.Println(fv.(Fn).f(), any(Empty{}) == any(Empty{}))
	c := a.(P)
	c.X = 10
	fmt.Println(c, a)
	var ms runtime.MemStats
	runtime.ReadMemStats(&ms)
	before := ms.Mallocs
	k := 0
	for i := range 1000 {
		x, y, _, _, _, _ := conv(i)
		if x != nil && y != nil {
			k++
		}
	}
	runtime.ReadMemStats(&ms)
	fmt.Println(k, ms.Mallocs-before < 100)
}
