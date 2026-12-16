package runtime

import "unsafe"

// Functions and lines of code addresses, which crates/rt/src/symtab.rs reads from
// the debug information. Oracle: symtab.go, traceback.go, extern.go, mprof.go.

// funcInfo is what a *Func points to: struct Func of symtab.rs. Those of inlined
// calls are made here and have the line of the address they were made for.
type funcInfo struct {
	name      string
	file      string
	line      int
	startLine int
	entryPC   uintptr
	inlined   bool
}

// frameInfo is struct Frame of symtab.rs.
type frameInfo struct {
	name      string
	file      string
	line      int
	startLine int
	entry     uintptr
	fn        *funcInfo // nil if inlined
	params    bool
	wrapper   bool
}

// raises reports whether wrappers that call the function are to be shown.
// Oracle: elideWrapperCalling.
func (f *frameInfo) raises() bool {
	return f.name == "runtime.gopanic" || f.name == "runtime.sigpanic" || f.name == "runtime.rtPanicWrap"
}

// pcFrames returns the calls that the instruction at pc is a part of, the
// innermost first. There are none outside of Go code.
func pcFrames(pc uintptr) []frameInfo {
	p, n := rt_pc_frames(pc)
	return unsafe.Slice(p, n)
}

// callFrames does the same for a return address. See the comment in the oracle's
// Frames.Next about addresses of functions.
func callFrames(pc uintptr) []frameInfo {
	if f := pcFrames(pc); len(f) > 0 && f[0].entry == pc {
		return f
	}
	return pcFrames(pc - 1)
}

// Frames may be used to get function/file/line information for a
// slice of PC values returned by [Callers].
type Frames struct {
	// callers is a slice of PCs that have not yet been expanded to frames.
	callers []uintptr

	// next has calls around the last one that callers lacks.
	next []frameInfo
	pc   uintptr
}

// Frame is the information returned by [Frames] for each call frame.
type Frame struct {
	// PC is the program counter for the location in this frame.
	// For a frame that calls another frame, this will be the
	// program counter of a call instruction. Because of inlining,
	// multiple frames may have the same PC value, but different
	// symbolic information.
	PC uintptr

	// Func is the Func value of this call frame. This may be nil
	// for non-Go code or fully inlined functions.
	Func *Func

	// Function is the package path-qualified function name of
	// this call frame. If non-empty, this string uniquely
	// identifies a single function in the program.
	// This may be the empty string if not known.
	// If Func is not nil then Function == Func.Name().
	Function string

	// File and Line are the file name and line number of the
	// location in this frame. For non-leaf frames, this will be
	// the location of a call. These may be the empty string and
	// zero, respectively, if not known. The file name uses
	// forward slashes, even on Windows.
	File string
	Line int

	// startLine is the line number of the beginning of the function in
	// this frame. Specifically, it is the line number of the func keyword
	// for Go functions. Note that //line directives can change the
	// filename and/or line number arbitrarily within a function, meaning
	// that the Line - startLine offset is not always meaningful.
	//
	// This may be zero if not known.
	startLine int

	// Entry point program counter for the function; may be zero
	// if not known. If Func is not nil then Entry ==
	// Func.Entry().
	Entry uintptr

	symbol string
}

// CallersFrames takes a slice of PC values returned by [Callers] and
// prepares to return function/file/line information.
// Do not change the slice until you are done with the [Frames].
func CallersFrames(callers []uintptr) *Frames { return &Frames{callers: callers} }

// advance makes next non-empty if there is another frame.
func (ci *Frames) advance() bool {
	for len(ci.next) == 0 && len(ci.callers) > 0 {
		ci.pc, ci.callers = ci.callers[0], ci.callers[1:]
		ci.next = callFrames(ci.pc)
		if len(ci.next) == 0 && cgoTracebackSet.symbolizer != nil {
			// Code of C, which the symbolizer of SetCgoTraceback may know (expandCgoFrames).
			p, n := rt_cgo_frames(ci.pc)
			ci.next = unsafe.Slice(p, n)
		}
	}
	return len(ci.next) > 0
}

// Next returns a [Frame] representing the next call frame in the slice
// of PC values. If it has already returned all call frames, Next
// returns a zero [Frame].
//
// The more result indicates whether the next call to Next will return
// a valid [Frame]. It does not necessarily indicate whether this call
// returned one.
//
// See the [Frames] example for idiomatic usage.
func (ci *Frames) Next() (frame Frame, more bool) {
	if !ci.advance() {
		return
	}
	f := &ci.next[0]
	frame = Frame{
		PC:        ci.pc,
		Func:      (*Func)(unsafe.Pointer(f.fn)),
		Function:  funcNameForPrint(f.name),
		File:      f.file,
		Line:      f.line,
		startLine: f.startLine,
		Entry:     f.entry,
		symbol:    f.name,
	}
	if frame.PC > f.entry {
		frame.PC--
	}
	ci.next = ci.next[1:]
	// The list of Callers has addresses of their own for the calls around an
	// inlined one. Lists of addresses from a printed stack trace lack them, but
	// the last address stands only for itself. As in the oracle.
	for len(ci.next) > 0 && ci.next[0].wrapper && !f.raises() {
		ci.next = ci.next[1:]
	}
	if len(ci.callers) == 0 || len(ci.next) > 0 && sameFrame(callFrames(ci.callers[0]), ci.next) {
		ci.next = nil
	}
	return frame, ci.advance()
}

func sameFrame(a, b []frameInfo) bool {
	return len(a) == len(b) && a[0].entry == b[0].entry && a[0].name == b[0].name && a[0].line == b[0].line
}

// A Func represents a Go function in the running binary.
type Func struct {
	opaque struct{} // unexported field to disallow conversions
}

func (f *Func) raw() *funcInfo { return (*funcInfo)(unsafe.Pointer(f)) }

// FuncForPC returns a *[Func] describing the function that contains the
// given program counter address, or else nil.
//
// If pc represents multiple functions because of inlining, it returns
// the *Func describing the innermost function, but with an entry of
// the outermost function.
//
//go:linkname FuncForPC
func FuncForPC(pc uintptr) *Func {
	fs := pcFrames(pc)
	if len(fs) == 0 {
		return nil
	}
	f := &fs[0]
	fn := f.fn
	if fn == nil {
		fn = &funcInfo{f.name, f.file, f.line, f.startLine, f.entry, true}
	}
	return (*Func)(unsafe.Pointer(fn))
}

// Name returns the name of the function.
func (f *Func) Name() string {
	if f == nil {
		return ""
	}
	return funcNameForPrint(f.raw().name)
}

// Entry returns the entry address of the function.
func (f *Func) Entry() uintptr { return f.raw().entryPC }

// FileLine returns the file name and line number of the
// source code corresponding to the program counter pc.
// The result will not be accurate if pc is not a program
// counter within f.
func (f *Func) FileLine(pc uintptr) (file string, line int) {
	if fn := f.raw(); fn.inlined {
		return fn.file, fn.line
	}
	if fs := pcFrames(pc); len(fs) > 0 {
		return fs[0].file, fs[0].line
	}
	return "?", 0
}

// funcNameForPrint replaces the type arguments in the names of instances by "...".
// There are two lists in the name of a generic method of a generic type.
func funcNameForPrint(name string) string {
	out := ""
	depth, start := 0, 0
	for i := 0; i < len(name); i++ {
		switch name[i] {
		case '[':
			if depth == 0 {
				out += name[start:i+1] + "..."
			}
			depth++
		case ']':
			if depth--; depth == 0 {
				start = i
			}
		}
	}
	if start == 0 {
		return name
	}
	return out + name[start:]
}

// callers fills pcbuf with the return addresses of its callers, after skipping
// skip of them. The first is the function that calls it.
//
//go:linkname callers
func callers(skip int, pcbuf []uintptr) int {
	if len(pcbuf) == 0 {
		return 0
	}
	return rt_callers(skip+1, &pcbuf[0], len(pcbuf))
}

// Modes of rt_traceback, besides the level in the low byte.
const (
	tracebackOthers = 0x100 // also the other goroutines
	tracebackThrow  = 0x200 // an error in the runtime
)

// tracebackSettings is struct Settings of symtab.rs.
type tracebackSettings struct {
	level        *uint32
	labels       *int32
	reasons      *string
	idle         *bool
	bubbleID     uintptr
	maxstacksize *uintptr
}

var settings = tracebackSettings{
	level:        &traceback_cache,
	labels:       (*int32)(unsafe.Pointer(&debug.tracebacklabels)),
	reasons:      &waitReasonStrings[0],
	idle:         &isIdleInSynctest[0],
	bubbleID:     unsafe.Offsetof(synctestBubble{}.id),
	maxstacksize: &maxstacksize,
}

// Stack formats a stack trace of the calling goroutine into buf
// and returns the number of bytes written to buf.
// If all is true, Stack formats stack traces of all other goroutines
// into buf after the trace for the current goroutine.
func Stack(buf []byte, all bool) int {
	if len(buf) == 0 {
		return 0
	}
	if !all {
		return rt_traceback(&buf[0], len(buf), 1, 1)
	}
	stw := stopTheWorld(stwAllGoroutinesStack)
	n := rt_traceback(&buf[0], len(buf), 1, 1|tracebackOthers)
	startTheWorld(stw)
	return n
}

//go:linkname runtime_FrameStartLine runtime/pprof.runtime_FrameStartLine
func runtime_FrameStartLine(f *Frame) int { return f.startLine }

//go:linkname runtime_FrameSymbolName runtime/pprof.runtime_FrameSymbolName
func runtime_FrameSymbolName(f *Frame) string { return f.symbol }

// runtime_expandFinalInlineFrame expands the final pc in stk to include all
// "callers" if pc is inline.
//
//go:linkname runtime_expandFinalInlineFrame runtime/pprof.runtime_expandFinalInlineFrame
func runtime_expandFinalInlineFrame(stk []uintptr) []uintptr {
	if len(stk) == 0 {
		return stk
	}
	pc := stk[len(stk)-1]
	raises := false
	for i, f := range callFrames(pc) {
		if i > 0 && (!f.wrapper || raises) {
			stk = append(stk, rt_outer_pc(pc, i))
		}
		raises = f.raises()
	}
	return stk
}

// SetCgoTraceback records three C functions to use to gather
// traceback information from C code.
func SetCgoTraceback(version int, traceback, context, symbolizer unsafe.Pointer) {
	if version != 0 {
		panic("unsupported version")
	}
	if cgoTracebackSet.traceback != nil && cgoTracebackSet.traceback != traceback ||
		cgoTracebackSet.context != nil && cgoTracebackSet.context != context ||
		cgoTracebackSet.symbolizer != nil && cgoTracebackSet.symbolizer != symbolizer {
		panic("call SetCgoTraceback only once")
	}
	cgoTracebackSet.traceback, cgoTracebackSet.context, cgoTracebackSet.symbolizer = traceback, context, symbolizer
	rt_set_cgo_traceback(traceback, context, symbolizer)
}

var cgoTracebackSet struct{ traceback, context, symbolizer unsafe.Pointer }

//go:linkname rt_set_cgo_traceback rt_set_cgo_traceback
func rt_set_cgo_traceback(traceback, context, symbolizer unsafe.Pointer)

//go:linkname rt_cgo_frames rt_cgo_frames
func rt_cgo_frames(pc uintptr) (*frameInfo, int)
