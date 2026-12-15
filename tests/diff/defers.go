package main

import (
	"errors"
	"fmt"
	"iter"
	"reflect"
	"runtime"
	"strings"
	"sync"
)

// Deferred calls that cannot recover, which are called directly at the end without a checkpoint, and those that can.

var mu sync.Mutex
var log []string

func note(s string) { log = append(log, s) }

//go:noinline
func locked(n int) int {
	mu.Lock()
	defer mu.Unlock()
	return n * 2
}

//go:noinline
func named(n int) (r int, err error) {
	defer func() { r += 10 }()
	defer note("named")
	if n < 0 {
		return 0, errors.New("negative")
	}
	r = n
	return
}

//go:noinline
func branches(a, b bool) (r string) {
	defer func() { r += "1" }()
	if a {
		defer func() { r += "2" }()
		if b {
			return "ab"
		}
	} else {
		defer func() { r += "3" }()
	}
	defer func() { r += "4" }()
	return "x"
}

//go:noinline
func panicsInDefer(n int) (r int) {
	defer func() { r++ }()
	defer func() {
		if n > 1 {
			panic(fmt.Sprint("deferred ", n))
		}
	}()
	return n
}

func catcher(f func() int) (r int, msg string) {
	defer func() {
		if e := recover(); e != nil {
			msg = fmt.Sprint(e)
			r = -1
		}
	}()
	return f(), ""
}

type closer struct{ name string }

func (c *closer) Close() error { note("close " + c.name); return nil }

type recoverer struct{}

func (recoverer) Recover() {
	if e := recover(); e != nil {
		note(fmt.Sprint("method recovered ", e))
	}
}

type outer struct{ recoverer }

//go:noinline
func viaMethodValue(n int) (r int) {
	var x recoverer
	defer x.Recover()
	r = n
	if n > 0 {
		panic("method value")
	}
	return
}

//go:noinline
func viaPromoted(n int) (r int) {
	var o outer
	defer o.Recover()
	r = n
	if n > 0 {
		panic("promoted")
	}
	return 7
}

//go:noinline
func viaFuncValue(f func()) (r int) {
	defer f()
	r = 1
	panic("func value")
}

type gen[T any] struct{ v T }

func (g gen[T]) rec() {
	if e := recover(); e != nil {
		note(fmt.Sprint("generic recovered ", e, " ", g.v))
	}
}

//go:noinline
func viaGeneric() (r int) {
	defer gen[string]{"s"}.rec()
	r = 3
	panic("generic")
}

//go:noinline
func deferredRecover() (r int) {
	defer func() {
		defer recover() // recovers nothing: it is not called by the panic sequence directly
		r = 5
	}()
	return 1
}

func innerDeferRecover() {
	defer recover()
	note("inner")
}

//go:noinline
func deferRecoverWhilePanicking() (r int) {
	defer innerDeferRecover() // a deferred function with defer recover(): recovers the panic
	r = 9
	panic("outer panic")
}

//go:noinline
func reflectCall() (r int) {
	defer func() {
		e := recover()
		note(fmt.Sprint("reflectCall recovered ", e != nil))
	}()
	f := func() {
		if e := recover(); e != nil {
			note("must not recover")
		}
	}
	defer reflect.ValueOf(f).Call(nil)
	panic("reflect")
}

//go:noinline
func makeFunc() (r int) {
	var f func()
	fv := reflect.MakeFunc(reflect.TypeOf(f), func([]reflect.Value) []reflect.Value {
		note(fmt.Sprint("makefunc recovered ", recover()))
		return nil
	})
	reflect.ValueOf(&f).Elem().Set(fv)
	defer f()
	r = 2
	panic("makefunc")
}

//go:noinline
func reflectMethod() {
	var r recoverer
	m := reflect.ValueOf(r).MethodByName("Recover").Interface().(func())
	defer m()
	panic("reflect method")
}

func seq(n int) iter.Seq[int] {
	return func(yield func(int) bool) {
		for i := range n {
			if !yield(i) {
				return
			}
		}
	}
}

//go:noinline
func rangeFunc(stop int) (r int) {
	defer func() {
		if e := recover(); e != nil {
			r = -100
		}
	}()
	for i := range seq(5) {
		defer func() { r += i }()
		if i == stop {
			panic("range body")
		}
	}
	return 0
}

//go:noinline
func rangeFuncNoRecover(n int) (r int) {
	for i := range seq(n) {
		defer func() { r += i * 10 }()
	}
	return 1
}

//go:noinline
func gotoLoop(n int) (r int) {
	i := 0
again:
	defer func() { r += i }()
	i++
	if i < n {
		goto again
	}
	return 100
}

//go:noinline
func afterLoop(n int) (r int) {
	for i := range n {
		r += i
	}
	defer func() { r *= 2 }()
	return r
}

//go:noinline
func goexitInDefer(done chan string) {
	defer func() { done <- "first" }()
	defer runtime.Goexit()
	defer func() { note("before goexit") }()
}

//go:noinline
func callerInDefer() (r string) {
	defer func() {
		_, file, line, _ := runtime.Caller(0)
		r = fmt.Sprint(file[strings.LastIndex(file, "/")+1:], ":", line > 0)
	}()
	return "x"
}

//go:noinline
func tracebackInDefer() (r string) {
	defer func() {
		buf := make([]byte, 4096)
		n := runtime.Stack(buf, false)
		r = fmt.Sprint(strings.Contains(string(buf[:n]), "main.tracebackInDefer"))
	}()
	return ""
}

//go:noinline
func manyDefers(n int) (r []int) {
	defer func() { r = append(r, 1) }()
	defer func() { r = append(r, 2) }()
	if n > 0 {
		defer func() { r = append(r, 3) }()
	}
	defer func() { r = append(r, 4) }()
	if n > 1 {
		defer func() { r = append(r, 5) }()
		if n > 2 {
			return
		}
	}
	defer func() { r = append(r, 6) }()
	defer func() { r = append(r, 7) }()
	defer func() { r = append(r, 8) }()
	defer func() { r = append(r, 9) }()
	return
}

//go:noinline
func closeAll(cs []*closer) {
	for _, c := range cs {
		defer c.Close()
	}
}

//go:noinline
func viaInterface(c interface{ Close() error }) {
	defer c.Close()
}

func main() {
	for range 3 {
		log = nil
		fmt.Println(locked(4))
		fmt.Println(named(3))
		fmt.Println(named(-1))
		for _, a := range []bool{false, true} {
			for _, b := range []bool{false, true} {
				fmt.Println(branches(a, b))
			}
		}
		fmt.Println(catcher(func() int { return panicsInDefer(1) }))
		fmt.Println(catcher(func() int { return panicsInDefer(2) }))
		fmt.Println(viaMethodValue(0), viaMethodValue(4))
		fmt.Println(viaPromoted(0), viaPromoted(4))
		fmt.Println(viaFuncValue(func() { note(fmt.Sprint("func value recovered ", recover())) }))
		fmt.Println(viaGeneric())
		fmt.Println(deferredRecover())
		fmt.Println(deferRecoverWhilePanicking())
		fmt.Println(catcher(func() int { return reflectCall() }))
		fmt.Println(makeFunc())
		func() {
			defer func() { note(fmt.Sprint("after reflect method ", recover())) }()
			reflectMethod()
		}()
		fmt.Println(rangeFunc(9), rangeFunc(2), rangeFuncNoRecover(3))
		fmt.Println(gotoLoop(3), afterLoop(4))
		done := make(chan string, 1)
		go goexitInDefer(done)
		fmt.Println(<-done)
		fmt.Println(callerInDefer(), tracebackInDefer())
		fmt.Println(manyDefers(0), manyDefers(1), manyDefers(2), manyDefers(3))
		closeAll([]*closer{{"a"}, {"b"}})
		viaInterface(&closer{"i"})
		for _, l := range log {
			fmt.Println(" ", l)
		}
	}
}
