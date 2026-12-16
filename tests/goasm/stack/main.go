// Assembly with gc's stack checks: growth of the stack past its first size, preemption at the check, runtime·memmove
// (design/goasm/03).
package main

import (
	"fmt"
	"runtime"
	"sync"
)

// Copies n bytes with runtime·memmove; it has a frame, so a stack check.
func copyBytes(dst, src *byte, n int)

// Uses a frame of 4 KB: the larger form of the stack check.
func bigFrame(x int) int

func deep(n int) int {
	var buf [1024]byte
	buf[n%1024] = byte(n)
	if n == 0 {
		return bigFrame(7)
	}
	return deep(n-1) + int(buf[n%1024])
}

// Calls the assembly at every depth, so that its check is the one that finds the stack too small at some depth.
func walk(n int) int {
	var b [100]byte
	b[n%100] = 1
	r := bigFrame(n) + int(b[n%100])
	if n > 0 {
		r += walk(n - 1)
	}
	return r
}

func main() {
	fmt.Println(walk(3000))
	src := []byte("hello, assembly")
	dst := make([]byte, len(src))
	copyBytes(&dst[0], &src[0], len(src))
	fmt.Println(string(dst), bigFrame(1))
	// About 300 KB of stack before the assembly runs.
	fmt.Println(deep(300))
	var wg sync.WaitGroup
	results := make([]int, 8)
	for g := range 8 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			s := 0
			for i := range 200000 {
				s += bigFrame(i)
				if i%50000 == 0 {
					runtime.GC()
				}
			}
			results[g] = s + deep(g*40)
		}()
	}
	wg.Wait()
	fmt.Println(results)
}
