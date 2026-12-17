// Parameters and results are noundef, except structs packed into words (design/llvm-hints/03).

package main

import "fmt"

type packed struct {
	a, b uint8
	c    uint16
	d    int32
	e    int64
}

//go:noinline
func swap(p packed) packed {
	p.a, p.b = p.b, p.a
	return p
}

//go:noinline
func ignores(p packed, x int) int { return x * 2 }

//go:noinline
func flag(xs []int, on bool) int {
	s := 0
	for _, x := range xs {
		if on {
			s += x
		} else {
			s -= x
		}
	}
	return s
}

//go:noinline
func both(x, y int) bool { return x > 0 && y < 10 }

func recovered(n int) (r int, err error) {
	defer func() {
		if e := recover(); e != nil {
			err = fmt.Errorf("recovered: %v", e)
		}
	}()
	r = 10 / n
	return r, nil
}

//go:noinline
func pair(s string) (string, int) { return s[1:], len(s) }

func main() {
	p := swap(packed{1, 2, 3, 4, 5})
	fmt.Println(p, ignores(p, 21))
	fmt.Println(flag([]int{1, 2, 3}, true), flag([]int{1, 2, 3}, false), both(1, 2), both(0, 2), both(1, 11))
	fmt.Println(recovered(2))
	fmt.Println(recovered(0))
	fmt.Println(pair("hello"))
}
