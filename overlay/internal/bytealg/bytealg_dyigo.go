package bytealg

import "unsafe"

// Implemented by crates/rt/src/bytealg.rs, where the oracle has assembly.

//go:linkname rt_index_byte rt_index_byte
//go:noescape
func rt_index_byte(p unsafe.Pointer, n int, c byte) int

//go:linkname rt_count_byte rt_count_byte
//go:noescape
func rt_count_byte(p unsafe.Pointer, n int, c byte) int

//go:linkname rt_index rt_index
//go:noescape
func rt_index(p unsafe.Pointer, n int, sep unsafe.Pointer, m int) int

//go:linkname rt_strcmp rt_strcmp
//go:noescape
func rt_strcmp(p unsafe.Pointer, n int, q unsafe.Pointer, m int) int32

func IndexByte(b []byte, c byte) int { return rt_index_byte(unsafe.Pointer(unsafe.SliceData(b)), len(b), c) }

func IndexByteString(s string, c byte) int { return rt_index_byte(unsafe.Pointer(unsafe.StringData(s)), len(s), c) }

func Count(b []byte, c byte) int { return rt_count_byte(unsafe.Pointer(unsafe.SliceData(b)), len(b), c) }

func CountString(s string, c byte) int { return rt_count_byte(unsafe.Pointer(unsafe.StringData(s)), len(s), c) }

func Compare(a, b []byte) int {
	return int(rt_strcmp(unsafe.Pointer(unsafe.SliceData(a)), len(a), unsafe.Pointer(unsafe.SliceData(b)), len(b)))
}

func CompareString(a, b string) int {
	return int(rt_strcmp(unsafe.Pointer(unsafe.StringData(a)), len(a), unsafe.Pointer(unsafe.StringData(b)), len(b)))
}

// As in index_amd64.go without AVX2.

const MaxBruteForce = 64

var MaxLen int = 31

// Index returns the index of the first instance of b in a, or -1 if b is not present in a.
// Requires 2 <= len(b) <= MaxLen.
func Index(a, b []byte) int {
	return rt_index(unsafe.Pointer(unsafe.SliceData(a)), len(a), unsafe.Pointer(unsafe.SliceData(b)), len(b))
}

// IndexString returns the index of the first instance of b in a, or -1 if b is not present in a.
// Requires 2 <= len(b) <= MaxLen.
func IndexString(a, b string) int {
	return rt_index(unsafe.Pointer(unsafe.StringData(a)), len(a), unsafe.Pointer(unsafe.StringData(b)), len(b))
}

// Cutover reports the number of failures of IndexByte we should tolerate
// before switching over to Index.
func Cutover(n int) int {
	// 1 error per 8 characters, plus a few slop to start.
	return (n + 16) / 8
}
