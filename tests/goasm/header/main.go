// go_asm.h: constants and offsets of fields of the package, used by its assembly (design/goasm/04).
package main

import "fmt"

const scale = 3
const big = 1 << 40
const flag = true

type point struct {
	x, y int32
	_    [3]byte
	z    int64
}

// (p.x + p.y) * scale + p.z + big, and the size of point.
func sumPoint(p *point) (int64, int)

func main() {
	fmt.Println(sumPoint(&point{x: 1, y: 2, z: 10}))
}
