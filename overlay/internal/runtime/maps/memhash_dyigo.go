package maps

import "unsafe"

// The AES variants are written in assembly.

func MemHash(p unsafe.Pointer, h, s uintptr) uintptr { return memHashFallback(p, h, s) }
func MemHash32(k uint32, h uintptr) uintptr           { return memHash32Fallback(k, h) }
func MemHash64(k uint64, h uintptr) uintptr           { return memHash64Fallback(k, h) }
func StrHash(s string, h uintptr) uintptr {
	return memHashFallback(unsafe.Pointer(unsafe.StringData(s)), h, uintptr(len(s)))
}

func checkMasksAndShiftsAlignment() bool { return true }
