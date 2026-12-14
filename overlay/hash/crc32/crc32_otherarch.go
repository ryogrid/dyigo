package crc32

import "unsafe"

// Implemented by crates/rt/src/crc32.rs, where the oracle has assembly.

//go:linkname rt_crc32_available rt_crc32_available
func rt_crc32_available() bool

//go:linkname rt_crc32_fold rt_crc32_fold
//go:noescape
func rt_crc32_fold(crc uint32, p unsafe.Pointer, n int, out *[16]byte)

//go:linkname rt_crc32c rt_crc32c
//go:noescape
func rt_crc32c(crc uint32, p unsafe.Pointer, n int) uint32

func archAvailableIEEE() bool { return rt_crc32_available() }

var archIeeeTable8 *slicing8Table

func archInitIEEE() { archIeeeTable8 = slicingMakeTable(IEEE) }

func archUpdateIEEE(crc uint32, p []byte) uint32 {
	if len(p) >= 64 {
		// What is left has the same remainder as the bytes before.
		var rest [16]byte
		n := len(p) &^ 15
		rt_crc32_fold(^crc, unsafe.Pointer(&p[0]), n, &rest)
		crc = slicingUpdate(^uint32(0), archIeeeTable8, rest[:])
		p = p[n:]
	}
	return slicingUpdate(crc, archIeeeTable8, p)
}

func archAvailableCastagnoli() bool { return rt_crc32_available() }

func archInitCastagnoli() {}

func archUpdateCastagnoli(crc uint32, p []byte) uint32 {
	return ^rt_crc32c(^crc, unsafe.Pointer(unsafe.SliceData(p)), len(p))
}
