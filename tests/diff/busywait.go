// Loops that wait for a variable set by another goroutine end, as with gc (risk R4, design/o4/07-racy-accesses.md).

package main

import "time"

var done bool

type S struct{ done bool; n int }

//go:noinline
func waitGlobal() {
	for !done {
	}
}

//go:noinline
func waitField(s *S) {
	for !s.done {
	}
}

var counter int

//go:noinline
func readCounter() int {
	last := 0
	for i := 0; i < 1000000000; i++ {
		last = counter
		if last > 100 {
			break
		}
	}
	return last
}

func main() {
	s := &S{}
	go func() {
		time.Sleep(10 * time.Millisecond)
		done = true
		s.done = true
		counter = 1000
	}()
	waitGlobal()
	println("global ok")
	waitField(s)
	println("field ok")
	println(readCounter())
}
