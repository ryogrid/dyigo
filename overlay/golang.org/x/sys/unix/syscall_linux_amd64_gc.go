package unix

import (
	"syscall"
	"unsafe"
)

// What asm_linux_amd64.s implements; replaces the file of declarations.

func gettimeofday(tv *Timeval) (err syscall.Errno) {
	_, _, err = syscall.RawSyscall(SYS_GETTIMEOFDAY, uintptr(unsafe.Pointer(tv)), 0, 0)
	return
}
