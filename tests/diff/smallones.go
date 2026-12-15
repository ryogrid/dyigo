package main

import (
	"fmt"
	"math/bits"
)

// Rotations with variable counts, make([]T, 0), len([]rune(s)).

//go:noinline
func rot(x uint64, k int) (uint8, uint16, uint32, uint64, uint) {
	return bits.RotateLeft8(uint8(x), k), bits.RotateLeft16(uint16(x), k), bits.RotateLeft32(uint32(x), k), bits.RotateLeft64(x, k), bits.RotateLeft(uint(x), k)
}

//go:noinline
func mk() ([]int, []struct{}, []string) {
	return make([]int, 0), make([]struct{}, 0, 0), make([]string, 0)
}

var sink []int

//go:noinline
func runes(s string) int { return len([]rune(s)) }

func main() {
	h := uint64(0)
	for k := -130; k <= 130; k++ {
		a, b, c, d, e := rot(0x0123456789abcdef, k)
		h = h*31 + uint64(a) + uint64(b)<<8 + uint64(c)<<16 + d + uint64(e)
		if k%37 == 0 {
			fmt.Println(k, a, b, c, d, e)
		}
	}
	fmt.Println(h, bits.RotateLeft32(1, -1), bits.RotateLeft8(0x81, 1))
	x, y, z := mk()
	fmt.Println(x == nil, y == nil, z == nil, len(x), cap(x), len(y), cap(z))
	x = append(x, 1, 2)
	sink = make([]int, 0)
	sink = append(sink, 3)
	z = append(z, "a")
	fmt.Println(x, sink, z, len(y))
	for _, s := range []string{"", "abc", "日本語", "a\xffb\xc0", "\xe6\x97", "🙂x"} {
		fmt.Println(runes(s), len([]rune(s)), len([]byte(s)))
	}
}
