package main

// #include "lib.h"
// #include <unistd.h>
// #include <time.h>
// #include "calls.h"
import "C"

import (
	"fmt"
	"os"
	"runtime"
	"sync"
	"unsafe"
)

//export goSub
func goSub(a, b C.int) C.int { return a - b }

//export goHandle
func goHandle(h C.uintptr_t) C.int { return handleValue(uintptr(h)) }

//export goMulti
func goMulti(n C.int, f float64) (C.int, float64) {
	s := make([]int, 0)
	for i := range 100 {
		s = append(s, i)
	}
	return n + C.int(len(s)), f * 2
}

//export goStrings
func goStrings(s string, b []byte, i any) (int, *C.char) {
	fmt.Println("in Go:", s, b, i)
	return len(s) + len(b), C.CString("result")
}

//export goRecurse
func goRecurse(n C.int) C.int {
	if n == 0 {
		runtime.GC()
		return 0
	}
	p := new([50]int)
	p[7] = int(n)
	r := C.recurse(n - 1)
	return r + C.int(p[7])
}

//export goPanic
func goPanic(n C.int) {
	defer fmt.Println("deferred", n)
	if n == 0 {
		panic("through C")
	}
	C.call_panic(n - 1)
}

func calls() {
	fmt.Println(C.on_thread(1000))
	fmt.Println(C.call_strings())
	fmt.Println(C.goRecurse(50))
	for range 3 {
		func() {
			defer func() { fmt.Println("recovered:", recover()) }()
			C.call_panic(2)
		}()
	}

	// Collections while goroutines are in C and call back.
	var wg sync.WaitGroup
	results := make([]int, 8)
	for i := range results {
		wg.Go(func() {
			for range 50 {
				results[i] += int(C.goRecurse(3))
			}
		})
	}
	// Signals do not cut sleep in C short.
	done := make(chan C.int)
	go func() { done <- C.sleep_ms(60) }()
	for range 20 {
		runtime.GC()
	}
	wg.Wait()
	fmt.Println(results, <-done)

	os.Setenv("CGO_TEST_VARIABLE", "set by Go")
	name := C.CString("CGO_TEST_VARIABLE")
	fmt.Println(C.GoString(C.getenv(name)))
	os.Unsetenv("CGO_TEST_VARIABLE")
	fmt.Println(C.getenv(name) == nil)
	C.free(unsafe.Pointer(name))
}
