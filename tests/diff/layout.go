package main
import "unsafe"
type T struct { A int16; B int64 }
func main() {
	var c, d T
	copy((*[16]byte)(unsafe.Pointer(&c))[:], "hello world!")
	c.A, c.B = 1, 2
	d.A, d.B = 1, 2
	println(c.A, c.B, d.A, d.B, c == d, unsafe.Sizeof(c), unsafe.Offsetof(d.B))
}
