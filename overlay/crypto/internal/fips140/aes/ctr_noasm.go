package aes

import "unsafe"

// CTR with AES-NI, as gc's ctr_asm.go (design/o4/02b-aes-gcm.md).

//go:linkname rt_aes_ctr rt_aes_ctr
//go:noescape
func rt_aes_ctr(nr int, enc, dst, src unsafe.Pointer, n int, ivlo, ivhi uint64)

func ctrBlocks1(b *Block, dst, src *[BlockSize]byte, ivlo, ivhi uint64) {
	if !supportsAES {
		ctrBlocks(b, dst[:], src[:], ivlo, ivhi)
	} else {
		rt_aes_ctr(b.rounds, unsafe.Pointer(&b.enc), unsafe.Pointer(dst), unsafe.Pointer(src), 1, ivlo, ivhi)
	}
}

func ctrBlocks2(b *Block, dst, src *[2 * BlockSize]byte, ivlo, ivhi uint64) {
	if !supportsAES {
		ctrBlocks(b, dst[:], src[:], ivlo, ivhi)
	} else {
		rt_aes_ctr(b.rounds, unsafe.Pointer(&b.enc), unsafe.Pointer(dst), unsafe.Pointer(src), 2, ivlo, ivhi)
	}
}

func ctrBlocks4(b *Block, dst, src *[4 * BlockSize]byte, ivlo, ivhi uint64) {
	if !supportsAES {
		ctrBlocks(b, dst[:], src[:], ivlo, ivhi)
	} else {
		rt_aes_ctr(b.rounds, unsafe.Pointer(&b.enc), unsafe.Pointer(dst), unsafe.Pointer(src), 4, ivlo, ivhi)
	}
}

func ctrBlocks8(b *Block, dst, src *[8 * BlockSize]byte, ivlo, ivhi uint64) {
	if !supportsAES {
		ctrBlocks(b, dst[:], src[:], ivlo, ivhi)
	} else {
		rt_aes_ctr(b.rounds, unsafe.Pointer(&b.enc), unsafe.Pointer(dst), unsafe.Pointer(src), 8, ivlo, ivhi)
	}
}
