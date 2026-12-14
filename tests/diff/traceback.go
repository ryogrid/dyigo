// Callers, functions and tracebacks.
package main

import (
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"runtime/debug"
	"strings"
	"sync"
	"time"
	"unsafe"
)

type List[T any] struct{ v []T }

func (l *List[T]) Each(f func(T)) {
	for _, x := range l.v {
		f(x)
	}
}

type Shower interface{ Show(int) }
type V struct{ a int }

func (v V) Show(n int) { show(n) }

type Outer struct{ V }

// show prints the calls of the program itself that led to it.
func show(n int) {
	pcs := make([]uintptr, 50)
	frames := runtime.CallersFrames(pcs[:runtime.Callers(0, pcs)])
	fmt.Print(n)
	for {
		f, more := frames.Next()
		if strings.HasPrefix(f.Function, "main.") {
			fmt.Print(" ", f.Function, ":", f.Line)
		} else if f.Function == "runtime.gopanic" || f.Function == "runtime.Callers" || f.Function == "runtime.goexit" {
			fmt.Print(" ", f.Function)
		}
		if !more {
			break
		}
	}
	pc, file, line, ok := runtime.Caller(1)
	if n != 12 { // the caller is in the runtime
		fmt.Println(" |", runtime.FuncForPC(pc).Name(), filepath.Base(file), line, ok)
	} else {
		fmt.Println(" |", runtime.FuncForPC(pc).Name())
	}
}

var inited = func() int { show(1); return 1 }()

func init() { show(2) }
func init() { func() { show(3) }() }

func generic[A, B any](a A, b B) {
	(&List[A]{[]A{a}}).Each(func(A) { show(4) })
}

func seq(yield func(int) bool) { yield(1) }

func calls() {
	generic(1, "a")
	var i Shower = V{1}
	i.Show(5)
	i = &V{1}
	i.Show(6)
	i = Outer{}
	i.Show(7)
	f := i.Show
	f(8)
	g := (*V).Show
	g(&V{}, 9)
	for x := range seq {
		func() { show(9 + x) }()
	}
	func() {
		defer show(11)
	}()
	done := make(chan bool)
	go func() {
		defer close(done)
		defer show(12)
		runtime.Goexit()
	}()
	<-done
	for _, f := range []any{calls, V.Show, generic[int, string]} {
		pc := **(**uintptr)(unsafe.Add(unsafe.Pointer(&f), 8))
		fn := runtime.FuncForPC(pc)
		file, line := fn.FileLine(fn.Entry())
		fmt.Println(fn.Name(), filepath.Base(file), line, fn == runtime.FuncForPC(pc))
	}
}

type S struct{ a, b *int }

//go:noinline
func (s *S) deref(x int) int {
	return x +
		*s.b
}

func div(a, b int) int {
	return 1 +
		a/
			b
}
func two() (int, int)  { panic("two") }
func boom() int        { panic("boom") }
func add(a, b int) int { return a + b }

// where prints the stack of the panic in f.
func where(f func()) {
	defer func() {
		fmt.Println(recover())
		os.Stdout.Write(debug.Stack())
	}()
	f()
}

func panics() {
	var a []int
	var m map[string]int
	var i any = 1
	var s *S
	where(func() { (&S{}).deref(1) })
	where(func() { div(1, 0) })
	where(func() {
		fmt.Sprint(
			1,
			a[2],
			3)
	})
	where(func() {
		m["a"] =
			1
	})
	where(func() {
		_ = i.(string)
	})
	where(func() {
		_ = add(
			1,
			boom())
	})
	where(func() {
		_ = a[1:2]
	})
	where(func() {
		fmt.Println("x",
			s.
				a)
	})
	where(func() {
		strings.
			NewReader("a").
			Seek(
				0, 7)
		strings.
			Repeat("a",
				-1)
	})
	where(func() {
		var e Shower
		e.
			Show(3)
	})
	where(func() { defer boom() })
	where(func() {
		a, b := two()
		_, _ = a, b
	})
	where(func() {
		c := make(chan int, 1)
		close(c)
		select {
		case c <- 1:
		default:
		}
	})
	where(func() {
		var f func(int)
		f(
			3)
	})
}

func deep(n int) {
	if n > 0 {
		deep(n - 1)
	} else {
		buf := make([]byte, 1<<16)
		os.Stdout.Write(buf[:runtime.Stack(buf, false)])
	}
	runtime.KeepAlive(n)
}

func waiting() {
	var mu sync.Mutex
	mu.Lock()
	for _, f := range []func(){
		func() { mu.Lock() },
		func() {
			var wg sync.WaitGroup
			wg.Add(1)
			wg.Wait()
		},
		func() {
			var rw sync.RWMutex
			rw.Lock()
			rw.RLock()
		},
		func() {
			c := sync.NewCond(&sync.Mutex{})
			c.L.Lock()
			c.Wait()
		},
		func() { select {} },
		func() { var c chan int; <-c },
		func() { var c chan int; c <- 1 },
		func() { c := make(chan int); <-c },
		func() { c := make(chan int); c <- 1 },
		func() {
			c, d := make(chan int), make(chan int)
			select {
			case <-c:
			case <-d:
			}
		},
		func() { time.Sleep(time.Hour) },
	} {
		go f()
	}
	time.Sleep(100 * time.Millisecond)
	fmt.Println(runtime.NumGoroutine())
	buf := make([]byte, 1<<16)
	os.Stdout.Write(buf[:runtime.Stack(buf, true)])
}

func main() {
	calls()
	panics()
	deep(120)
	waiting()
	debug.SetTraceback("all")
	defer func() {
		defer func() { panic("second") }()
		panic(recover())
	}()
	var s *S
	println(*s.b)
}
