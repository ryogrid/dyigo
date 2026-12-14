package runtime

import "unsafe"

// Placeholders for the table of functions and lines, and for tracebacks.
// Oracle: symtab.go, traceback.go, stubs of extern.go and mprof.go.

// Frames may be used to get function/file/line information for a
// slice of PC values returned by [Callers].
type Frames struct {
	callers []uintptr
}

// Frame is the information returned by [Frames] for each call frame.
type Frame struct {
	PC       uintptr
	Func     *Func
	Function string
	File     string
	Line     int

	startLine int
	Entry     uintptr
}

// CallersFrames takes a slice of PC values returned by [Callers] and
// prepares to return function/file/line information.
func CallersFrames(callers []uintptr) *Frames { return &Frames{callers: callers} }

// Next returns a [Frame] representing the next call frame in the slice
// of PC values.
func (ci *Frames) Next() (frame Frame, more bool) { return }

// A Func represents a Go function in the running binary.
type Func struct {
	opaque struct{} // unexported field to disallow conversions
}

// FuncForPC returns a *[Func] describing the function that contains the
// given program counter address, or else nil.
func FuncForPC(pc uintptr) *Func { return nil }

// Name returns the name of the function.
func (f *Func) Name() string {
	if f == nil {
		return ""
	}
	throw("runtime.Func is not implemented")
	return ""
}

// Entry returns the entry address of the function.
func (f *Func) Entry() uintptr {
	throw("runtime.Func is not implemented")
	return 0
}

// FileLine returns the file name and line number of the
// source code corresponding to the program counter pc.
func (f *Func) FileLine(pc uintptr) (file string, line int) {
	throw("runtime.Func is not implemented")
	return
}

// callers fills pcbuf with the return addresses of the callers of the
// function that called it, after skipping skip of them.
func callers(skip int, pcbuf []uintptr) int { return 0 }

// traceback prints the stacks of a fatal error.
func traceback(gp *g) {
	print("goroutine ", gp.goid, " [running]:\n")
}

// Stack formats a stack trace of the calling goroutine into buf
// and returns the number of bytes written to buf.
// If all is true, Stack formats stack traces of all other goroutines
// into buf after the trace for the current goroutine.
func Stack(buf []byte, all bool) int {
	b := append([]byte("goroutine "), itoa(make([]byte, 20), getg().goid)...)
	return copy(buf, append(b, " [running]:\n"...))
}

// GoroutineProfile returns n, the number of records in the active goroutine stack profile.
func GoroutineProfile(p []StackRecord) (n int, ok bool) {
	n = NumGoroutine()
	if n > len(p) {
		return n, false
	}
	clear(p[:n])
	return n, true
}

//go:linkname runtime_FrameStartLine runtime/pprof.runtime_FrameStartLine
func runtime_FrameStartLine(f *Frame) int { return f.startLine }

//go:linkname runtime_FrameSymbolName runtime/pprof.runtime_FrameSymbolName
func runtime_FrameSymbolName(f *Frame) string { return f.Function }

//go:linkname runtime_expandFinalInlineFrame runtime/pprof.runtime_expandFinalInlineFrame
func runtime_expandFinalInlineFrame(stk []uintptr) []uintptr { return stk }

// SetCgoTraceback records three C functions to use to gather
// traceback information from C code.
func SetCgoTraceback(version int, traceback, context, symbolizer unsafe.Pointer) {}
