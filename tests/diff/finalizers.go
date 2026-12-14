package main

import (
	"fmt"
	"runtime"
)

// Finalizers with results: in registers, in memory, and both. The results are dropped.

type T struct {
	v int
	p *int
}
type small struct {
	a, b byte
	c    bool
}

var ch = make(chan int, 1)

//go:noinline
func set(i int, f any) {
	t := &T{v: i}
	runtime.SetFinalizer(t, f)
}

func main() {
	for i, f := range []any{
		func(t *T) { ch <- t.v },
		func(t *T) int { ch <- t.v; return 1 },
		func(t *T) [4]int { ch <- t.v; return [4]int{1, 2, 3, 4} },
		func(t *T) [5]int { ch <- t.v; return [5]int{1, 2, 3, 4, 5} },
		func(t *T) (string, []byte) { ch <- t.v; return "a", []byte("b") },
		func(t *T) ([9]string, int, [7]float64) { ch <- t.v; return [9]string{}, 1, [7]float64{1} },
		func(t *T) ([8]small, error) { ch <- t.v; return [8]small{}, nil },
		func(t *T) [2000]byte { ch <- t.v; return [2000]byte{} },
		func(t any) [4]int { ch <- t.(*T).v; return [4]int{} },
		func(t any) [5]int { ch <- t.(*T).v; return [5]int{} },
		func(t fmt.Stringer) (a, b, c [6]int) { ch <- len(t.String()); return },
	} {
		done := make(chan bool)
		go func() { set(i, f); done <- true }()
		<-done
		runtime.GC()
		fmt.Println(i, <-ch)
	}
}

func (t *T) String() string { return "0123456789"[:t.v] }
