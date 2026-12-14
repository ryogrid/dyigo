package main

import (
	"fmt"
	"runtime"
	"runtime/debug"
)

var sink []byte

// Collections are off, except for those that the memory limit and runtime.GC ask for.
func main() {
	fmt.Println(debug.SetGCPercent(-1))
	runtime.GC()
	fill := func() (n uint32) {
		var a, b runtime.MemStats
		runtime.ReadMemStats(&a)
		for range 1000 {
			sink = make([]byte, 100000)
		}
		runtime.ReadMemStats(&b)
		return b.NumGC - a.NumGC
	}
	fmt.Println(fill())
	debug.SetMemoryLimit(20 << 20)
	fmt.Println(fill() > 2)
	fmt.Println(debug.SetGCPercent(100))
}
