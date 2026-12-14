package cpu

// No optional instructions are reported: they would be used in assembly only, which
// dyigo does not compile.

func cpuid(eaxArg, ecxArg uint32) (eax, ebx, ecx, edx uint32) { return }
func xgetbv() (eax, edx uint32)                               { return }
