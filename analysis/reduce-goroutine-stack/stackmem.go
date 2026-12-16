// stackmem starts N goroutines that each recurse to a depth, then park shallow, and reports the resident memory
// and page tables that this added. Usage: go run stackmem.go N DEPTH (or dyigo run).

package main

import (
	"fmt"
	"os"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"
)

//go:noinline
func deep(n int) int {
	var pad [64]byte
	pad[n%64] = byte(n)
	if n == 0 {
		return int(pad[0])
	}
	return deep(n-1) + int(pad[n%64])
}

func rss() (int, int) {
	b, _ := os.ReadFile("/proc/self/status")
	var r, pt int
	for _, l := range strings.Split(string(b), "\n") {
		f := strings.Fields(l)
		if len(f) > 1 && f[0] == "VmRSS:" {
			r, _ = strconv.Atoi(f[1])
		}
		if len(f) > 1 && f[0] == "VmPTE:" {
			pt, _ = strconv.Atoi(f[1])
		}
	}
	return r, pt
}

func main() {
	n, _ := strconv.Atoi(os.Args[1])
	depth, _ := strconv.Atoi(os.Args[2])
	r0, p0 := rss()
	var wg sync.WaitGroup
	block := make(chan struct{})
	for range n {
		wg.Add(1)
		go func() {
			deep(depth) // a burst of stack use, then parked shallow
			wg.Done()
			<-block
		}()
	}
	wg.Wait()
	runtime.GC()
	runtime.GC()
	time.Sleep(100 * time.Millisecond)
	r1, p1 := rss()
	fmt.Printf("%d goroutines, burst depth %d: RSS +%d KB (%.1f KB each), page tables +%d KB\n", n, depth, r1-r0, float64(r1-r0)/float64(n), p1-p0)
}
