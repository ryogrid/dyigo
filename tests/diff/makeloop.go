// A make of a variable size that does not escape, too large for the frame, gets its array from the heap once and reuses it,
// cleared, while it is large enough (design/o5/09).

package main

import "fmt"

//go:noinline
func fill(b []byte, x int) int {
	s := 0
	for i := range b {
		b[i] += byte(x + i)
		s += int(b[i])
	}
	return s
}

func grows(n int) int {
	s := 0
	for i := range n {
		buf := make([]byte, 200+i*50, 300+i*60) // larger each time
		buf = buf[:cap(buf)]                    // the whole capacity must be zero
		s += fill(buf, i)
	}
	return s
}

func shrinks(n int) int {
	s := 0
	for i := range n {
		buf := make([]uint64, 400-i*30)
		for j := range buf {
			s += int(buf[j]) // zero
			buf[j] = uint64(i + j)
		}
		s += int(buf[len(buf)-1])
	}
	return s
}

func main() {
	fmt.Println(grows(10), shrinks(10))
}
