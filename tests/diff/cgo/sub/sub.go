// Package sub is a second package with C code, whose names are its own.
package sub

// #cgo CFLAGS: -DSCALE=3 -I${SRCDIR}
// #cgo LDFLAGS: -lm
// #include <math.h>
// static double scale(double x) { return sqrt(x) * SCALE; }
// static int add(int a, int b) { return a - b; }
import "C"

func Scale(x float64) float64 { return float64(C.scale(C.double(x))) }
func Add(a, b int) int        { return int(C.add(C.int(a), C.int(b))) }
