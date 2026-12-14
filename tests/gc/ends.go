// Tests that arrays stay alive while only a loop uses them (risk R1, crates/llvm/src/keep.rs): each loop computes
// addresses in an array that fills its size class, and collections run in between. Run with
// DYIGO_GCSTRESS=1 GODEBUG=clobberfree=1. LLVM 18 happens to keep the arrays alive here without that pass too, so this
// does not show that the pass is needed.
package main

import (
	"fmt"
	"os"
)

type pair struct{ a, b int }

var sink any

//go:noinline
func garbage(n int) int {
	sink = make([]int, n&7+1)
	sink = make([]byte, 1<<(n%12))
	return n
}

func fail(name string, got, want int) {
	if got != want {
		fmt.Println(name, "got", got, "want", want)
		os.Exit(1)
	}
}

//go:noinline
func fresh(n int) []int {
	s := make([]int, n)
	for i := range s {
		s[i] = i + 1
	}
	return s
}

//go:noinline
func up(n int) (t int) {
	s := fresh(n)
	for i := range s {
		t += garbage(s[i])
	}
	return
}

//go:noinline
func down(n int) (t int) {
	s := fresh(n)
	for i := len(s) - 1; i >= 0; i-- {
		t += garbage(s[i])
	}
	return
}

//go:noinline
func neighbours(n int) (t int) {
	s := fresh(n)
	for i := 1; i < len(s); i++ {
		t += garbage(s[i]) - garbage(s[i-1])
	}
	return
}

//go:noinline
func several(n int) (t int) {
	a, b, c := fresh(n), fresh(n), fresh(n)
	for i := range n {
		t += garbage(a[i]) + garbage(b[n-1-i]) - garbage(c[i])
	}
	return
}

//go:noinline
func nested(n int) (t int) {
	m := make([][]int, n)
	for i := range m {
		m[i] = fresh(n)
	}
	for i := range m {
		for j := range m[i] {
			t += garbage(m[j][i])
		}
	}
	return
}

//go:noinline
func structs(n int) (t int) {
	s := make([]pair, n)
	for i := range s {
		s[i] = pair{i, 1}
	}
	for i := range s {
		t += garbage(s[i].b)
		t += garbage(s[i].a)
	}
	return
}

//go:noinline
func vectors(n int) (t int) {
	s := fresh(n)
	for range 50 {
		for i := range s {
			t += s[i]
		}
	}
	return
}

//go:noinline
func text(n int) (t int) {
	b := make([]byte, n)
	for i := range b {
		b[i] = 'x'
	}
	s := string(b)
	b = nil
	for i := 0; i < len(s); i++ {
		t += garbage(int(s[i]))
	}
	return
}

func main() {
	for range 20 {
		for _, n := range []int{1, 2, 4, 8, 16, 32, 64, 128} {
			sum := n * (n + 1) / 2
			fail("up", up(n), sum)
			fail("down", down(n), sum)
			fail("neighbours", neighbours(n), n-1)
			fail("several", several(n), sum)
			fail("structs", structs(n), n*(n-1)/2+n)
			fail("text", text(n*8), n*8*'x')
			if n <= 32 {
				fail("nested", nested(n), n*sum)
			}
			fail("vectors", vectors(n*64), 50*(n*64)*(n*64+1)/2)
		}
	}
	fmt.Println("ok")
}
