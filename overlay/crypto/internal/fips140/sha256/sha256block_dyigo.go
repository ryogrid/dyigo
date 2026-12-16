package sha256

import (
	"crypto/internal/impl"
	"unsafe"
)

// The SHA extensions, implemented by crates/rt/src/sha.rs where gc has assembly (design/o4/02-crypto-instructions.md).

//go:linkname rt_sha_available rt_sha_available
func rt_sha_available() bool

//go:linkname rt_sha256_blocks rt_sha256_blocks
//go:noescape
func rt_sha256_blocks(h *[8]uint32, p unsafe.Pointer, n int)

var useSHANI = rt_sha_available()

func init() {
	impl.Register("sha256", "SHA-NI", &useSHANI)
}

func block(dig *Digest, p []byte) {
	if useSHANI {
		rt_sha256_blocks(&dig.h, unsafe.Pointer(unsafe.SliceData(p)), len(p)&^(chunk-1))
	} else {
		blockGeneric(dig, p)
	}
}
