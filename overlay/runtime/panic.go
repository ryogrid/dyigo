package runtime

import (
	"internal/abi"
	"internal/bytealg"
	"internal/runtime/sys"
	"unsafe"
)

// _panic is struct Panic of crates/rt/src/panic.rs, which runs deferred calls
// and recovers.
type _panic struct {
	arg        any
	recovered  bool
	goexit     bool
	repanicked bool
	link       *_panic
}

// Functions called by generated code, with the names it uses.

// gopanic implements the predeclared function panic.
//
//go:linkname gopanic
func gopanic(e any) {
	if e == nil {
		if debug.panicnil.Load() != 1 {
			e = new(PanicNilError)
		} else {
			panicnil.IncNonDefault()
		}
	}
	p := efaceOf(&e)
	rt_panic(unsafe.Pointer(p._type), p.data)
}

var panicnil = &godebugInc{name: "panicnil"}

// signalInfo describes the memory fault that led to the current panic. crates/rt
// clears it when the panic is recovered.
type signalInfo struct {
	sig, code, addr, pc uintptr
}

// sigpanic is called for nil dereferences, which generated code checks for. In the
// oracle the hardware finds them.
//
//go:linkname sigpanic rt_panic_nil
func sigpanic() {
	*rt_signal_info() = signalInfo{sig: _SIGSEGV, code: 1, pc: sys.GetCallerPC()}
	panicmem()
}

func panicmem() { panic(memoryError) }

//go:linkname panicdivide rt_panic_divide
func panicdivide() { panic(divideError) }

//go:linkname panicshift rt_panic_shift
func panicshift() { panic(shiftError) }

//go:linkname goPanicIndex rt_panic_index
func goPanicIndex(x int64, y int, signed bool) {
	panic(boundsError{x: x, signed: signed, y: y, code: abi.BoundsIndex})
}

// kind: 0 = high bound against capacity, 1 = high against length,
// 2 = low against high, 3 = max against capacity, 4 = high against max,
// 5 = max against length (arrays), 6 = low against high with a max;
// plus 8 if x is unsigned.
//
//go:linkname goPanicSlice rt_panic_slice
func goPanicSlice(x int64, y int, kind int32) {
	code := [...]abi.BoundsErrorCode{
		abi.BoundsSliceAcap, abi.BoundsSliceAlen, abi.BoundsSliceB, abi.BoundsSlice3Acap, abi.BoundsSlice3B,
		abi.BoundsSlice3Alen, abi.BoundsSlice3C,
	}[kind&7]
	panic(boundsError{x: x, signed: kind&8 == 0, y: y, code: code})
}

//go:linkname panicSliceConvert rt_panic_to_array
func panicSliceConvert(have, want int) {
	panic(boundsError{x: int64(want), signed: true, y: have, code: abi.BoundsConvert})
}

func panicmemAddr(addr uintptr) {
	panic(errorAddressString{msg: "invalid memory address or nil pointer dereference", addr: addr})
}

var shiftError = error(errorString("negative shift amount"))
var divideError = error(errorString("integer divide by zero"))
var overflowError = error(errorString("integer overflow"))
var memoryError = error(errorString("invalid memory address or nil pointer dereference"))

func panicoverflow() { panic(overflowError) }

var rangeDoneError = error(errorString("range function continued iteration after function for loop body returned false"))
var rangePanicError = error(errorString("range function continued iteration after loop body panic"))
var rangeExhaustedError = error(errorString("range function continued iteration after whole loop exit"))
var rangeMissingPanicError = error(errorString("range function recovered a loop body panic and did not resume panicking"))

//go:linkname panicrangestate rt_panic_range_state
func panicrangestate(state int) {
	switch abi.RF_State(state) {
	case abi.RF_DONE:
		panic(rangeDoneError)
	case abi.RF_PANIC:
		panic(rangePanicError)
	case abi.RF_EXHAUSTED:
		panic(rangeExhaustedError)
	case abi.RF_MISSING_PANIC:
		panic(rangeMissingPanicError)
	}
	throw("unexpected state passed to panicrangestate")
}

// unsafeCheck checks the arguments of unsafe.Slice with elements of the given
// size, and of unsafe.String (size -1).
//
//go:linkname unsafeCheck rt_unsafe_slice_check
func unsafeCheck(p unsafe.Pointer, n int, size int) {
	if size < 0 {
		unsafestring(p, n)
		return
	}
	if n < 0 {
		panicunsafeslicelen()
	}
	if p == nil {
		if n > 0 {
			panicunsafeslicenilptr()
		}
		return
	}
	if size != 0 && uintptr(n) > -uintptr(p)/uintptr(size) {
		panicunsafeslicelen()
	}
}

// Functions called by crates/rt.

// rtError raises an error found by crates/rt: an errorString, a plainError,
// the comparison of an uncomparable type, or a nil dereference.
func rtError(kind int, p unsafe.Pointer, n int) {
	switch kind {
	case 0:
		panic(errorString(gostringn((*byte)(p), n)))
	case 1:
		panic(plainError(gostringn((*byte)(p), n)))
	case 2:
		panic(errorString("comparing uncomparable type " + toRType((*_type)(p)).string()))
	}
	sigpanic()
}

// rtFatalPanic ends the program after a panic that nothing recovered.
func rtFatalPanic(p *_panic) {
	preprintpanics(p)
	gp := getg()
	startpanic(gp)
	// startpanic has increased panicking, so main will wait for this.
	runningPanicDefers.Add(-1)
	printpanics(p)
	dopanic(gp)
}

// rtSigpanic runs after a memory fault on the stack of the goroutine that
// caused it.
func rtSigpanic(sig uint32, code, addr, pc uintptr) {
	gp := getg()
	*rt_signal_info() = signalInfo{sig: uintptr(sig), code: code, addr: addr, pc: pc}
	if sig == _SIGSEGV && addr < 4096 {
		panicmem()
	}
	if gp.paniconfault {
		panicmemAddr(addr)
	}
	print("unexpected fault address ", hex(addr), "\n")
	throw("fault")
}

// preprintpanics calls all needed methods before anything is printed.
func preprintpanics(p *_panic) {
	defer func() {
		text := "panic while printing panic value"
		switch r := recover().(type) {
		case nil:
			// nothing to do
		case string:
			throw(text + ": " + r)
		default:
			throw(text + ": type " + toRType(efaceOf(&r)._type).string())
		}
	}()
	for p != nil {
		if p.link != nil && *efaceOf(&p.link.arg) == *efaceOf(&p.arg) {
			// This panic contains the same value as the next one in the chain.
			// Mark it as repanicked. We will skip printing it twice in a row.
			p.link.repanicked = true
			p = p.link
			continue
		}
		switch v := p.arg.(type) {
		case error:
			p.arg = v.Error()
		case stringer:
			p.arg = v.String()
		}
		p = p.link
	}
}

func printPreFatalDeferPanic(p *_panic) {
	// Don`t call preprintpanics, because
	// don't want to call String/Error on the panicked values.
	// When we fatal we really want to just print and exit,
	// no more executing user Go code.
	for x := p; x != nil; x = x.link {
		if x.link != nil && *efaceOf(&x.link.arg) == *efaceOf(&x.arg) {
			// This panic contains the same value as the next one in the chain.
			// Mark it as repanicked. We will skip printing it twice in a row.
			x.link.repanicked = true
		}
	}
	if p != nil {
		printpanics(p)
		// make fatal have the same indentation as non-first panics.
		print("\t")
	}
}

func printpanics(p *_panic) {
	if p.link != nil {
		printpanics(p.link)
		if p.link.repanicked {
			return
		}
		if !p.link.goexit {
			print("\t")
		}
	}
	if p.goexit {
		return
	}
	print("panic: ")
	printpanicval(p.arg)
	if p.recovered && p.repanicked {
		print(" [recovered, repanicked]")
	} else if p.recovered {
		print(" [recovered]")
	}
	print("\n")
}

var paniclk mutex

// startpanic makes other goroutines that panic wait, for this one will end the
// program. Oracle: startpanic_m.
func startpanic(gp *g) {
	gp.m.dying++
	switch gp.m.dying {
	case 1:
		panicking.Add(1)
		rt_crashing()
		lock(&paniclk)
	case 2:
		// Something failed while printing.
		print("panic during panic\n")
	default:
		exit(4)
	}
}

// dopanic prints the traceback of its caller's caller and exits. Oracle: dopanic_m.
func dopanic(gp *g) {
	if s := rt_signal_info(); s.sig != 0 {
		name := "SIGSEGV: segmentation violation"
		if s.sig == _SIGBUS {
			name = "SIGBUS: bus error"
		}
		print("[signal ", name, " code=", hex(s.code), " addr=", hex(s.addr), " pc=", hex(s.pc), "]\n")
	}
	level, all, crash := gotraceback()
	if level > 0 {
		print("\n")
		mode := int(level)
		if all {
			mode |= tracebackOthers
		}
		if gp.m.throwing >= throwTypeRuntime {
			mode |= tracebackThrow
		}
		rt_traceback(nil, 0, 2, mode)
	}
	if crash {
		rt_abort()
	}
	exit(2)
}

// A PanicNilError happens when code calls panic(nil).
//
// Before Go 1.21, programs that called panic(nil) observed recover returning nil.
// Starting in Go 1.21, programs that call panic(nil) observe recover returning a *PanicNilError.
// Programs can change back to the old behavior by setting GODEBUG=panicnil=1.
type PanicNilError struct {
	// This field makes PanicNilError structurally different from
	// any other struct in this package, and the _ makes it different
	// from any struct in other packages too.
	_ [0]*PanicNilError
}

func (*PanicNilError) Error() string { return "runtime error: panic called with nil argument" }
func (*PanicNilError) RuntimeError() {}

//go:linkname throw
func throw(s string) {
	fatalthrow(s, throwTypeRuntime)
}

// fatal is for errors of the user; runtime frames are not of interest.
//
//go:linkname fatal
func fatal(s string) {
	fatalthrow(s, throwTypeUser)
}

func fatalthrow(s string, t throwType) {
	gp := getg()
	if gp.m.throwing == throwTypeNone {
		gp.m.throwing = t
	}
	startpanic(gp)
	if t == throwTypeUser {
		printPreFatalDeferPanic(rt_current_panic())
	}
	print("fatal error: ")
	printindented(s)
	print("\n")
	dopanic(gp)
}

// setCrashFD is simpler than the original, as crates/rt also writes to the descriptor.
//
//go:linkname setCrashFD
func setCrashFD(fd uintptr) uintptr {
	if panicking.Load() > 0 {
		return ^uintptr(0)
	}
	old := rt_crash_fd(fd)
	// As in the original: another goroutine may already use the old descriptor.
	if panicking.Load() > 0 {
		return ^uintptr(0)
	}
	return old
}

//go:linkname sync_throw sync.throw
func sync_throw(s string) { throw(s) }

//go:linkname sync_fatal sync.fatal
func sync_fatal(s string) { fatal(s) }

//go:linkname rand_fatal crypto/rand.fatal
func rand_fatal(s string) { fatal(s) }

//go:linkname sysrand_fatal crypto/internal/sysrand.fatal
func sysrand_fatal(s string) { fatal(s) }

//go:linkname fips_fatal crypto/internal/fips140.fatal
func fips_fatal(s string) { fatal(s) }

//go:linkname maps_fatal internal/runtime/maps.fatal
func maps_fatal(s string) { fatal(s) }

//go:linkname internal_sync_throw internal/sync.throw
func internal_sync_throw(s string) { throw(s) }

//go:linkname internal_sync_fatal internal/sync.fatal
func internal_sync_fatal(s string) { fatal(s) }

//go:linkname cgroup_throw internal/runtime/cgroup.throw
func cgroup_throw(s string) { throw(s) }

// Goexit terminates the goroutine that calls it. No other goroutine is affected.
// Goexit runs all deferred calls before terminating the goroutine. Because Goexit
// is not a panic, any recover calls in those deferred functions will return nil.
//
// Calling Goexit from the main goroutine terminates that goroutine
// without func main returning. Since func main has not returned,
// the program continues execution of other goroutines.
// If all other goroutines exit, the program crashes.
func Goexit() { rt_goexit() }

// panicCheck1 turns errors inside of the runtime into fatal ones in the oracle,
// where it can tell them by the caller.
func panicCheck1(pc uintptr, msg string) {}

// rtPanicWrap is called by the method wrappers of pointer types for methods
// with value receivers, if the pointer is nil.
func rtPanicWrap(typ, meth string) {
	panic(plainError("value method " + typ + "." + meth + " called using nil *" + typ[bytealg.LastIndexByteString(typ, '.')+1:] + " pointer"))
}

func panicwrap() {}
