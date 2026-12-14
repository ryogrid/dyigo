package main

import (
	"fmt"
	"math"
	"math/bits"
	"os"
)

type F float64

//go:noinline
func f1(x, y, z float64) float64 { return x*y + z }

//go:noinline
func f2(x, y, z float64) float64 { return float64(x*y) + z }

//go:noinline
func f3(x, y, z float64) float64 { t := x * y; return t + z }

//go:noinline
func f4(x, y, z float64) float64 { t := float64(x * y); return t + z }

//go:noinline
func f5(x, y float32, z float64) float64 { return float64(x*y) + z }

//go:noinline
func c1(x, y, z complex128) complex128 { return complex128(x*y) + z }
func main() {
	// Not constants, since LLVM would compute with them without fusing anything.
	one := float64(len(os.Args))
	x, y, z := 0.1*one, 10*one, -one
	fmt.Println(f1(x, y, z), f2(x, y, z), f3(x, y, z), f4(x, y, z), math.FMA(x, y, z), f5(float32(x), float32(y), z), F(x*y)+F(z))
	fmt.Println(c1(complex(x, 0), complex(y, 0), complex(z, 0)))
	for _, v := range []float64{0, math.Copysign(0, -1), 0.5, -0.5, 1.5, 2.5, -2.5, 1e300, math.Inf(1), math.NaN()} {
		fmt.Println(math.Floor(v), math.Ceil(v), math.Trunc(v), math.RoundToEven(v))
	}
	fmt.Println(bits.Add64(math.MaxUint64, 1, 1))
	fmt.Println(bits.Sub64(0, 1, 1))
	fmt.Println(bits.Div64(5, 7, 11))
	fmt.Println(bits.OnesCount8(255), bits.Len8(0), bits.Len8(200), bits.TrailingZeros8(0), bits.TrailingZeros16(0), bits.Len16(300))
	defer func() {
		fmt.Println(recover())
		func() { defer func() { fmt.Println(recover()) }(); bits.Div64(1, 2, 0) }()
	}()
	bits.Div64(5, 7, 5)
}
