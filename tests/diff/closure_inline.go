// Closures that allocate, called once through a variable, are inlined before escape analysis (design/o5/03).

package main

import (
	"fmt"
	"strconv"
)

type T struct{ a, b int }

func byValue(n int) int {
	k := 3
	mk := func(i int) *T { return &T{i, i * k} }
	s := 0
	for i := range n {
		s += mk(i).b
	}
	return s
}

func byRef(n int) (int, int) {
	var last *T
	count := 0
	keep := func(i int) {
		last = &T{i, count}
		count++
	}
	for i := range n {
		keep(i)
	}
	count += 100
	return last.a, count
}

func nested() string {
	mk := func(x int) func() string {
		name := "n" + strconv.Itoa(x)
		return func() string { return name + "!" }
	}
	f := mk(7)
	return f()
}

func copied() *T {
	mk := func() *T { return &T{1, 2} }
	g := mk
	return g()
}

func perIteration() []func() int {
	var fs []func() int
	for i := range 3 {
		mk := func() func() int { v := i * 10; return func() int { return v } }
		fs = append(fs, mk())
	}
	return fs
}

func twice(x int) *T {
	mk := func() *T { return &T{x, 1} }
	if x > 5 {
		mk = func() *T { return &T{x, 2} }
	}
	return mk()
}

func panics(i int) (r string) {
	defer func() {
		if e := recover(); e != nil {
			r = fmt.Sprint("recovered: ", e)
		}
	}()
	get := func(s []int) *T { return &T{s[i], 0} }
	return strconv.Itoa(get([]int{1, 2}).a)
}

func main() {
	fmt.Println(byValue(10))
	fmt.Println(byRef(5))
	fmt.Println(nested(), *copied())
	for _, f := range perIteration() {
		fmt.Print(f(), " ")
	}
	fmt.Println(*twice(3), *twice(9))
	fmt.Println(panics(1), panics(5))
}
