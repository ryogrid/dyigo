package syscall

import "unsafe"

// What asm_linux_amd64.s implements.

func rawSyscallNoError(trap, a1, a2, a3 uintptr) (r1, r2 uintptr) {
	r1, r2, _ = RawSyscall(trap, a1, a2, a3)
	return
}

// rawVforkSyscall does a fork instead: LLVM may let the code of parent and child
// use the same stack slots for different things.
func rawVforkSyscall(trap, a1, a2, a3 uintptr) (r1 uintptr, err Errno) {
	const vfork = CLONE_VM | CLONE_VFORK
	if trap == _SYS_clone3 {
		(*cloneArgs)(unsafe.Pointer(a1)).flags &^= vfork
	} else {
		a1 &^= vfork
	}
	r1, _, err = RawSyscall6(trap, a1, a2, a3, 0, 0, 0)
	return
}

func gettimeofday(tv *Timeval) (err Errno) {
	_, _, err = RawSyscall(SYS_GETTIMEOFDAY, uintptr(unsafe.Pointer(tv)), 0, 0)
	return
}
