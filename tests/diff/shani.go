// Digests of SHA-256 and SHA-1, with the SHA extensions where the processor has them.

package main

import (
	"crypto/sha1"
	"crypto/sha256"
	"fmt"
)

func main() {
	b := make([]byte, 3000)
	for i := range b {
		b[i] = byte(i*7 + i>>3)
	}
	h1, h2 := sha256.New(), sha1.New()
	for n := 0; n <= 3000; n += 37 {
		x, y := sha256.Sum256(b[:n]), sha1.Sum(b[:n])
		h1.Write(x[:])
		h2.Write(y[:])
	}
	fmt.Printf("%x\n%x\n%x\n", h1.Sum(nil), h2.Sum(nil), sha256.Sum224(b))
}
