// Measures the collector: throughput of programs that allocate with a live heap, pauses, peak memory.
//
//	go run gc.go [live MB] [goroutines] [seconds]
package main

import (
	"fmt"
	"os"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"sync/atomic"
	"time"
)

type node struct {
	l, r *node
	key  int
	val  []byte
}

// insert and remove change a tree that stays at the same size.
func insert(n *node, k int, v []byte) *node {
	if n == nil {
		return &node{key: k, val: v}
	}
	if k < n.key {
		n.l = insert(n.l, k, v)
	} else if k > n.key {
		n.r = insert(n.r, k, v)
	} else {
		n.val = v
	}
	return n
}

func arg(i, def int) int {
	if len(os.Args) > i {
		n, _ := strconv.Atoi(os.Args[i])
		return n
	}
	return def
}

func main() {
	mb, workers, secs := arg(1, 200), arg(2, 4), arg(3, 5)
	const nodeSize = 64 + 128 + 48 // with a string and a map entry
	per := mb << 20 / nodeSize / workers
	var ops, stop atomic.Int64
	ready := make(chan bool)
	for w := range workers {
		go func() {
			x := uint32(w*7919 + 1)
			next := func() int {
				x ^= x << 13
				x ^= x >> 17
				x ^= x << 5
				return int(x>>3) % per
			}
			var t *node
			m := map[string]*node{}
			for i := range per {
				t = insert(t, next(), make([]byte, 100+i%28))
			}
			ready <- true
			n := int64(0)
			for ; stop.Load() == 0; n++ {
				k := next()
				t = insert(t, k, make([]byte, 100+k%28))
				s := "key" + strconv.Itoa(k)
				m[s] = t
				if len(m) > 10000 {
					clear(m)
				}
			}
			ops.Add(n)
			ready <- true
		}()
	}
	for range workers {
		<-ready
	}
	var m0, m1 runtime.MemStats
	runtime.ReadMemStats(&m0)
	// How late does a goroutine wake up that sleeps for 1 ms?
	var late []time.Duration
	start := time.Now()
	for time.Since(start) < time.Duration(secs)*time.Second {
		t := time.Now()
		time.Sleep(time.Millisecond)
		late = append(late, time.Since(t)-time.Millisecond)
	}
	runtime.ReadMemStats(&m1)
	stop.Store(1)
	for range workers {
		<-ready
	}
	elapsed := time.Since(start)
	n := min(int(m1.NumGC-m0.NumGC), 256)
	var pauses []time.Duration
	for i := range n {
		pauses = append(pauses, time.Duration(m1.PauseNs[(int(m1.NumGC)-1-i+256)%256]))
	}
	show := func(v []time.Duration) string {
		if len(v) == 0 {
			return "-"
		}
		slices.Sort(v)
		at := func(q float64) time.Duration { return v[int(q*float64(len(v)-1))].Round(time.Microsecond) }
		return fmt.Sprint(at(0.5), " / ", at(0.99), " / ", at(1))
	}
	status, _ := os.ReadFile("/proc/self/status")
	peak := ""
	for l := range strings.Lines(string(status)) {
		if s, ok := strings.CutPrefix(l, "VmHWM:"); ok {
			peak = strings.TrimSpace(s)
		}
	}
	fmt.Printf("%.2f M ops/s, %d collections, pauses (50%%, 99%%, max) %s, late %s, GC CPU %.1f%%, heap %d MB, peak %s\n",
		float64(ops.Load())/elapsed.Seconds()/1e6, m1.NumGC-m0.NumGC, show(pauses), show(late), m1.GCCPUFraction*100, m1.HeapAlloc>>20, peak)
}
