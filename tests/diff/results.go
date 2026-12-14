// Results that do not fit in registers, with stacks that grow at the call.
package main

import (
	"errors"
	"fmt"
	"reflect"
)

type V struct{ a, b, c float64 }
type P [3]*int

//go:noinline
func sliceErr(n int, s []int, f func(int) int) ([]int, error) {
	var page [700]int
	for i := range page {
		page[i] = f(i + n)
	}
	if n == 0 {
		return nil, errors.New("zero")
	}
	return append(s, page[n%700]), nil
}

//go:noinline
func many(n int, x string) (string, float64, []byte, error, complex128, V, int8) {
	return x + "!", float64(n) / 2, []byte(x), nil, complex(1, float64(n)), V{1, 2, 3}, int8(n)
}

//go:noinline
func ptrs(i, j *int) (P, *int, map[string]int, bool) {
	return P{i, j, i}, j, map[string]int{"a": *i}, true
}

//go:noinline
func page(p *[2000]int, i, k int) {
	if i < 0 {
		page(p, i+1, k) // so that it checks the stack
	}
	p[(i+k)%2000] = i
}

//go:noinline
func call(f func(int) (any, bool, error), i int) (any, bool, error) {
	f(i)
	return f(i)
}

// grow reaches deeper in each call, so that some call of sliceErr is the one that grows the stack.
//
//go:noinline
func grow(depth, k int) (string, error) {
	var pad [20]int
	pad[depth%20] = k
	total := 0
	s, err := sliceErr(depth, []int{1, 2}, func(i int) int { total += i; return i * k })
	if err == nil && (len(s) != 3 || s[2] != (depth%700+depth)*k || s[0] != 1 || total == 0) {
		panic(fmt.Sprint("wrong: ", depth, s, total))
	}
	a, b, c, e, f, g, h := many(depth, "x")
	if a != "x!" || b != float64(depth)/2 || string(c) != "x" || e != nil || imag(f) != float64(depth) || g.c != 3 || h != int8(depth) {
		panic(fmt.Sprint("wrong: ", depth, a, b, c, e, f, g, h))
	}
	// LLVM has only one register for the address of results and that of the closure on this path.
	list := []func(int) (any, bool, error){
		func(i int) (any, bool, error) { var p [2000]int; page(&p, i, k); return p[k%2000] + k, total > 0, err },
		func(i int) (any, bool, error) {
			var p [2000]int
			page(&p, i, k)
			return p[k%1999] + k + 1, total > 0, err
		},
		func(i int) (any, bool, error) {
			var p [2000]int
			page(&p, i, k)
			return p[k%1998] + k + 2, total > 0, err
		},
		func(i int) (any, bool, error) {
			var p [2000]int
			page(&p, i, k)
			return p[k%1997] + k + 3, total > 0, err
		},
	}
	if x, ok, err := call(list[depth%4], depth); ok != (total > 0) || x.(int) < k || (err == nil) != (depth != 0) {
		panic(fmt.Sprint("wrong: ", depth, x, ok, err))
	}
	if depth < 300 {
		return grow(depth+1, k+pad[(depth+1)%20])
	}
	return a, err
}

type I interface {
	ptrs(i, j *int) (P, *int, map[string]int, bool)
}
type T struct{}

func (T) ptrs(i, j *int) (P, *int, map[string]int, bool) { return ptrs(j, i) }

func main() {
	done := make(chan bool)
	for k := range 4 {
		go func() {
			fmt.Println(grow(k, 3))
			done <- true
		}()
		<-done
	}
	fmt.Println(sliceErr(0, nil, func(i int) int { return i }))
	fmt.Println(many(5, "abc"))
	i, j := 1, 2
	p, q, m, ok := I(T{}).ptrs(&i, &j)
	fmt.Println(*p[0], *p[1], *p[2], *q, m, ok)
	for _, v := range reflect.ValueOf(many).Call([]reflect.Value{reflect.ValueOf(7), reflect.ValueOf("r")}) {
		fmt.Print(v, " ")
	}
	fmt.Println()
	f := reflect.MakeFunc(reflect.TypeOf(many), func(a []reflect.Value) []reflect.Value {
		return reflect.ValueOf(many).Call(a)
	}).Interface().(func(int, string) (string, float64, []byte, error, complex128, V, int8))
	fmt.Println(f(3, "made"))
}
