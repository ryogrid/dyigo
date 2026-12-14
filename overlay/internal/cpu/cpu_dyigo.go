package cpu

import _ "unsafe" // for go:linkname

// doinit reports no optional instructions: the library would use them in
// assembly only, which dyigo does not compile.
func doinit() {}

// Name returns an empty string, meaning unknown.
func Name() string { return "" }

// goamd64 is set by the compiler.
var goamd64 int32 = 1

func getGOAMD64level() int32 { return goamd64 }

func cpuid(eaxArg, ecxArg uint32) (eax, ebx, ecx, edx uint32) {
	var r [4]uint32
	rt_cpuid(eaxArg, ecxArg, &r)
	return r[0], r[1], r[2], r[3]
}

//go:linkname rt_cpuid rt_cpuid
func rt_cpuid(eaxArg, ecxArg uint32, r *[4]uint32)
