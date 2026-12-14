package main

import (
	"fmt"
	"runtime"
	"sync/atomic"
)

// Loops that call only small functions, which have no check of the stack, can be stopped.

type I interface{ f() }
type A struct{ n int }
type B struct{ n int }

func (a *A) f() { a.n++ }
func (b *B) f() { b.n += 2 }

//go:noinline
func direct(p *int) { *p++ }

var fn = func() {}
var x I

var last, n uint32

func spin(p *uint32) {
	for atomic.LoadUint32(&last) == 0 {
		atomic.StoreUint32(p, atomic.LoadUint32(&last))
	}
	done <- true
}

var done = make(chan bool)

func main() {
	if len(runtime.Version()) == 0 {
		fn = func() { fmt.Println() }
	}
	runtime.GOMAXPROCS(6)
	var stop atomic.Bool
	var started atomic.Int32
	run := func(loop func()) {
		go func() {
			started.Add(1)
			loop()
			done <- true
		}()
	}
	run(func() {
		for !stop.Load() {
			fn()
		}
	})
	run(func() {
		var i I = &A{}
		if started.Load() > 100 {
			i = &B{}
		}
		for !stop.Load() {
			i.f()
		}
	})
	run(func() {
		n := 0
		for !stop.Load() {
			direct(&n)
		}
	})
	run(func() {
		for !stop.Load() {
		}
	})
	go spin(&n)
	for started.Load() < 4 {
		runtime.Gosched()
	}
	for range 5 {
		runtime.GC()
	}
	stop.Store(true)
	atomic.StoreUint32(&last, 1)
	for range 5 {
		<-done
	}
	fmt.Println("ok")
}
