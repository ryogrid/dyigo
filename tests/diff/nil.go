package main

import (
	"fmt"
	"runtime"
)

type T struct {
	a, b int
	big  [5000]byte
	c    int
}

//go:noinline
func get(t *T) int { return t.b }

//go:noinline
func set(t *T, v int) { t.a = v }

//go:noinline
func far(t *T) int { return t.c }

//go:noinline
func two(t, u *T) int {
	x := t.b
	return x + u.a
}
func try(name string, f func()) {
	defer func() {
		e := recover()
		_, isErr := e.(runtime.Error)
		var pcs [10]uintptr
		n := runtime.Callers(0, pcs[:])
		fr := runtime.CallersFrames(pcs[:n])
		for {
			x, more := fr.Next()
			if x.Function != "" && x.File != "" && len(x.Function) > 5 && x.Function[:5] == "main." {
				fmt.Print(x.Function, ":", x.Line, " ")
			}
			if !more {
				break
			}
		}
		fmt.Println(name, e, isErr)
	}()
	f()
}
func main() {
	t := &T{b: 5}
	for i := 0; i < 3; i++ {
		try("get", func() { get(nil) })
		try("set", func() { set(nil, 1) })
		try("far", func() { far(nil) })
		try("two", func() { two(t, nil) })
		try("two", func() { two(nil, t) })
	}
	fmt.Println(get(t))
}
