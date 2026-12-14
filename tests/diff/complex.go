package main

type C complex64

func main() {
	a := complex(1, 2)
	b := 3 - 4i
	println(a+b, a-b, a*b, a/b, -a, a == b, a != complex(1, 2))
	println(real(a), imag(b))
	c := C(a)
	c *= 2
	println(c, complex128(c), c == 2+4i)
	var z complex128
	println(a/z, z/z)
	m := map[complex128]string{1i: "i", 2: "two"}
	println(m[1i], m[complex(2, 0)])
	var e any = c
	println(e == any(C(2+4i)), e == any(complex64(2+4i)))
	const k = (1 + 2i) * (1 - 2i)
	println(k, real(k) == 5, int(k))
	var f32 float32 = 1.5
	println(complex(f32, 2))
}
