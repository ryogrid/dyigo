// AES, CTR and GCM (AES-NI and PCLMULQDQ where the processor has them): keys of 3 sizes, nonces of 3, lengths 0 to 1100.

package main

import (
	"crypto/aes"
	"crypto/cipher"
	"crypto/sha256"
	"fmt"
)

func main() {
	h := sha256.New()
	msg := make([]byte, 1100)
	for i := range msg {
		msg[i] = byte(i * 13)
	}
	for _, kl := range []int{16, 24, 32} {
		key := msg[100 : 100+kl]
		b, _ := aes.NewCipher(key)
		var blk [16]byte
		b.Encrypt(blk[:], msg[:16])
		b.Decrypt(blk[:], blk[:])
		fmt.Println(kl, blk == [16]byte(msg[:16]))
		for _, ns := range []int{12, 8, 16} {
			g, _ := cipher.NewGCMWithNonceSize(b, ns)
			for n := 0; n <= 1100; n += 31 {
				out := g.Seal(nil, msg[:ns], msg[:n], msg[n/2:n/2+n%40])
				h.Write(out)
				p, err := g.Open(nil, msg[:ns], out, msg[n/2:n/2+n%40])
				if err != nil || string(p) != string(msg[:n]) {
					fmt.Println("open failed", kl, ns, n, err)
				}
			}
		}
		s := cipher.NewCTR(b, msg[:16])
		c := make([]byte, 1000)
		s.XORKeyStream(c, msg[:1000])
		h.Write(c)
	}
	fmt.Printf("%x\n", h.Sum(nil))
}
