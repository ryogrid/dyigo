package sha1

import (
	"crypto/internal/impl"
	"unsafe"
)

// The SHA extensions, implemented by crates/rt/src/sha.rs where gc has assembly (design/o4/02-crypto-instructions.md).

//go:linkname rt_sha_available rt_sha_available
func rt_sha_available() bool

//go:linkname rt_sha1_blocks rt_sha1_blocks
//go:noescape
func rt_sha1_blocks(h *[5]uint32, p unsafe.Pointer, n int)

var useSHANI = rt_sha_available()

func init() {
	impl.Register("sha1", "SHA-NI", &useSHANI)
}

// In pieces, since the code of the runtime has no polls.
const piece = 64 << 10

func block(dig *digest, p []byte) {
	if !useSHANI {
		blockGeneric(dig, p)
		return
	}
	p = p[:len(p)&^(chunk-1)]
	for len(p) > 0 {
		n := min(len(p), piece)
		rt_sha1_blocks(&dig.h, unsafe.Pointer(unsafe.SliceData(p)), n)
		p = p[n:]
	}
}
