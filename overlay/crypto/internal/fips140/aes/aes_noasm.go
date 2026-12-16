package aes

import (
	"crypto/internal/impl"
	"unsafe"
)

// AES with AES-NI, implemented by crates/rt/src/aes.rs where gc has assembly (design/o4/02b-aes-gcm.md). As gc's aes_asm.go.

//go:linkname rt_aes_available rt_aes_available
func rt_aes_available() bool

//go:linkname rt_aes_expand rt_aes_expand
//go:noescape
func rt_aes_expand(nr int, key, enc, dec unsafe.Pointer)

//go:linkname rt_aes_encrypt rt_aes_encrypt
//go:noescape
func rt_aes_encrypt(nr int, enc, dst, src unsafe.Pointer)

//go:linkname rt_aes_decrypt rt_aes_decrypt
//go:noescape
func rt_aes_decrypt(nr int, dec, dst, src unsafe.Pointer)

var supportsAES = rt_aes_available()

func init() {
	impl.Register("aes", "AES-NI", &supportsAES)
}

func checkGenericIsExpected() {
	if supportsAES {
		panic("crypto/aes: internal error: using generic implementation despite hardware support")
	}
}

type block struct {
	blockExpanded
}

func newBlock(c *Block, key []byte) *Block {
	switch len(key) {
	case aes128KeySize:
		c.rounds = aes128Rounds
	case aes192KeySize:
		c.rounds = aes192Rounds
	case aes256KeySize:
		c.rounds = aes256Rounds
	}
	if supportsAES {
		rt_aes_expand(c.rounds, unsafe.Pointer(&key[0]), unsafe.Pointer(&c.enc[0]), unsafe.Pointer(&c.dec[0]))
	} else {
		expandKeyGeneric(&c.blockExpanded, key)
	}
	return c
}

// EncryptionKeySchedule is used from the GCM implementation to access the
// precomputed AES key schedule.
func EncryptionKeySchedule(c *Block) []uint32 {
	return c.enc[:c.roundKeysSize()]
}

func encryptBlock(c *Block, dst, src []byte) {
	if supportsAES {
		_, _ = dst[15], src[15]
		rt_aes_encrypt(c.rounds, unsafe.Pointer(&c.enc[0]), unsafe.Pointer(&dst[0]), unsafe.Pointer(&src[0]))
	} else {
		encryptBlockGeneric(&c.blockExpanded, dst, src)
	}
}

func decryptBlock(c *Block, dst, src []byte) {
	if supportsAES {
		_, _ = dst[15], src[15]
		rt_aes_decrypt(c.rounds, unsafe.Pointer(&c.dec[0]), unsafe.Pointer(&dst[0]), unsafe.Pointer(&src[0]))
	} else {
		decryptBlockGeneric(&c.blockExpanded, dst, src)
	}
}
