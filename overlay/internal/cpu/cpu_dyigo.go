package cpu

import _ "unsafe" // for go:linkname

// doinit reports no optional instructions: the library would use them in
// assembly only, which dyigo does not compile.
func doinit() {}

// Name returns the CPU name given by the vendor, as gc's: testing prints it in the line "cpu:", and benchstat pairs results by it.
// The original reads maxExtendedFunctionInformation, which doinit sets there.
func Name() string {
	if max, _, _, _ := cpuid(0x80000000, 0); max < 0x80000004 {
		return ""
	}
	data := make([]byte, 0, 3*4*4)
	for _, leaf := range []uint32{0x80000002, 0x80000003, 0x80000004} {
		eax, ebx, ecx, edx := cpuid(leaf, 0)
		data = appendBytes(data, eax, ebx, ecx, edx)
	}
	for len(data) > 0 && data[0] == ' ' {
		data = data[1:]
	}
	for i, c := range data {
		if c == '\x00' {
			data = data[:i]
			break
		}
	}
	return string(data)
}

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
