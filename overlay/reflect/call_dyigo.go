package reflect

import (
	"internal/abi"
	"internal/goarch"
	"sync"
	"unsafe"
)

// Calls of functions with a signature known only at run time need code made by
// the compiler for each func type of the program (design/03-codegen.md,
// crates/emit/src/calls.rs). Types made by FuncOf that are not identical to one
// of these have none. Func values of such a type can only be made by this
// package, so all their closures begin with makeFuncCtxt, and calling them
// through reflection needs no such code either.

type funcCode struct {
	typ *funcType
	// call is a func(fn, frame unsafe.Pointer, rcvr bool), which calls the
	// closure fn with the arguments in frame and stores the results there.
	call unsafe.Pointer
	// stub is the code of functions of this type that begin with makeFuncCtxt.
	stub uintptr
}

//go:linkname funcCodes rt_reflect_calls
func funcCodes() (unsafe.Pointer, int)

func findFuncCode(t *funcType) *funcCode {
	p, n := funcCodes()
	codes := unsafe.Slice((*funcCode)(p), n)
	for i := range codes {
		if codes[i].typ == t {
			return &codes[i]
		}
	}
	for i := range codes {
		if haveIdenticalUnderlyingType(&codes[i].typ.Type, &t.Type, true) {
			return &codes[i]
		}
	}
	return nil
}

// frameType is what funcLayout returns.
type frameType struct {
	abi.Type
	ftyp *funcType
	rcvr bool
	code *funcCode // nil if there is none
}

func funcLayout(t *funcType, rcvr *abi.Type) (frametype *abi.Type, framePool *sync.Pool, abid abiDesc) {
	if t.Kind() != abi.Func {
		panic("reflect: funcLayout of non-func type " + stringFor(&t.Type))
	}
	if rcvr != nil && rcvr.Kind() == abi.Interface {
		panic("reflect: funcLayout with interface receiver " + stringFor(rcvr))
	}
	k := layoutKey{t, rcvr}
	if lti, ok := layoutCache.Load(k); ok {
		lt := lti.(layoutType)
		return lt.t, lt.framePool, lt.abid
	}

	abid = newAbiDesc(t, rcvr)
	x := &frameType{
		Type: abi.Type{
			Align_:   goarch.PtrSize,
			Size_:    align(abid.retOffset+abid.ret.stackBytes, goarch.PtrSize),
			PtrBytes: uintptr(abid.stackPtrs.n) * goarch.PtrSize,
		},
		ftyp: t,
		rcvr: rcvr != nil,
		code: findFuncCode(t),
	}
	if abid.stackPtrs.n > 0 {
		x.GCData = &abid.stackPtrs.data[0]
	}
	s := "funcargs(" + stringFor(&t.Type) + ")"
	if rcvr != nil {
		s = "methodargs(" + stringFor(rcvr) + ")(" + stringFor(&t.Type) + ")"
	}
	x.Str = resolveReflectName(newName(s, "", false, false))

	framePool = &sync.Pool{New: func() any {
		return unsafe_New(&x.Type)
	}}
	lti, _ := layoutCache.LoadOrStore(k, layoutType{
		t:         &x.Type,
		framePool: framePool,
		abid:      abid,
	})
	lt := lti.(layoutType)
	return lt.t, lt.framePool, lt.abid
}

func call(stackArgsType *abi.Type, f, stackArgs unsafe.Pointer, stackArgsSize, stackRetOffset, frameSize uint32, regArgs *abi.RegArgs) {
	frame := (*frameType)(unsafe.Pointer(stackArgsType))
	// A deferred method value may recover, but not a function called by a
	// deferred call of Value.Call.
	forwardRecover(abi.FuncPCABI0(methodValueCall), *(*uintptr)(f))

	if frame.code == nil {
		if frame.rcvr {
			panic("reflect: no code to call methods of type " + stringFor(&frame.ftyp.Type))
		}
		ctxt := (*makeFuncCtxt)(f)
		var retValid bool
		ctxt.impl(ctxt, stackArgs, &retValid, regArgs)
		return
	}
	w := unsafe.Pointer(&frame.code.call)
	(*(*func(fn, frame unsafe.Pointer, rcvr bool))(unsafe.Pointer(&w)))(f, stackArgs, frame.rcvr)
}

// forwardRecover lets the function with code pointer to recover if the one with
// code pointer from may (design/03-codegen.md).
//
//go:linkname forwardRecover rt_defer_forward
func forwardRecover(from, to uintptr)

// makeFuncCtxt is the beginning of all closures made by this package. The stub
// in fn calls impl with its closure and a frame of arguments and results.
type makeFuncCtxt struct {
	fn      uintptr
	impl    func(ctxt *makeFuncCtxt, frame unsafe.Pointer, retValid *bool, regs *abi.RegArgs)
	stack   *bitVector
	argLen  uintptr
	regPtrs abi.IntArgRegBitmap
}

// The stub passes no registers.
var _ [0]struct{} = [unsafe.Sizeof(abi.RegArgs{})]struct{}{}

// stubFor returns the code of a closure of type t.
func stubFor(t *funcType) uintptr {
	frametype, _, _ := funcLayout(t, nil)
	if code := (*frameType)(unsafe.Pointer(frametype)).code; code != nil {
		return code.stub
	}
	return abi.FuncPCABI0(makeFuncStub)
}

func MakeFunc(typ Type, fn func(args []Value) (results []Value)) Value {
	t := typ.common()
	typ = toType(t) // for #80332, ensure t's exported methods are not shadowed
	if typ.Kind() != Func {
		panic("reflect: call of MakeFunc with non-Func type")
	}
	ftyp := (*funcType)(unsafe.Pointer(t))
	impl := &makeFuncImpl{
		makeFuncCtxt: makeFuncCtxt{fn: stubFor(ftyp), impl: runMakeFunc},
		ftyp:         ftyp,
		fn:           fn,
	}
	return Value{t, unsafe.Pointer(impl), flag(Func)}
}

func runMakeFunc(ctxt *makeFuncCtxt, frame unsafe.Pointer, retValid *bool, regs *abi.RegArgs) {
	impl := (*makeFuncImpl)(unsafe.Pointer(ctxt))
	if impl.fn != nil {
		forwardRecover(ctxt.fn, **(**uintptr)(unsafe.Pointer(&impl.fn)))
	}
	callReflect(impl, frame, retValid, regs)
}

// makeFuncStub is the code of functions whose type has no stub. Only compiled
// code that converted the func value with package unsafe can call it.
func makeFuncStub() {
	panic("reflect: call of a function whose type made by FuncOf is not a type of the program")
}

// methodValueCall only stands for all stubs of method values.
func methodValueCall() {
	panic("reflect: methodValueCall is not a function")
}

func makeMethodValue(op string, v Value) Value {
	if v.flag&flagMethod == 0 {
		panic("reflect: internal error: invalid use of makeMethodValue")
	}

	// Ignoring the flagMethod bit, v describes the receiver, not the method type.
	fl := v.flag & (flagRO | flagAddr | flagIndir)
	fl |= flag(v.typ().Kind())
	rcvr := Value{v.typ(), v.ptr, fl}

	// v.Type returns the actual type of the method value.
	ftyp := (*funcType)(unsafe.Pointer(v.Type().(*rtype)))
	fv := &methodValue{
		makeFuncCtxt: makeFuncCtxt{fn: stubFor(ftyp), impl: runMethodValue},
		method:       int(v.flag) >> flagMethodShift,
		rcvr:         rcvr,
	}

	// Cause panic if method is not appropriate.
	// The panic would still happen during the call if we omit this,
	// but we want Interface() and other operations to fail early.
	methodReceiver(op, fv.rcvr, fv.method)

	return Value{ftyp.Common(), unsafe.Pointer(fv), v.flag&flagRO | flag(Func)}
}

func runMethodValue(ctxt *makeFuncCtxt, frame unsafe.Pointer, retValid *bool, regs *abi.RegArgs) {
	forwardRecover(ctxt.fn, abi.FuncPCABI0(methodValueCall))
	callMethod((*methodValue)(unsafe.Pointer(ctxt)), frame, retValid, regs)
}

// methodExpr is the func value of a Method of a type. Its code is that of the
// function with the receiver as first parameter; impl is used by call if the
// program does not contain the type of this function.
type methodExpr struct {
	makeFuncCtxt
	ftyp *funcType
	rcvr *abi.Type
	ifn  unsafe.Pointer
	mtyp *funcType
}

func (t *rtype) Method(i int) (m Method) {
	if t.Kind() == Interface {
		tt := (*interfaceType)(unsafe.Pointer(t))
		return tt.Method(i)
	}
	methods := t.exportedMethods()
	if i < 0 || i >= len(methods) {
		panic("reflect: Method index out of range")
	}
	p := methods[i]
	pname := t.nameOff(p.Name)
	m.Name = pname.Name()
	ft := (*funcType)(unsafe.Pointer(t.typeOff(p.Mtyp)))
	in := make([]Type, 0, 1+ft.NumIn())
	in = append(in, t)
	for _, arg := range ft.InSlice() {
		in = append(in, toRType(arg))
	}
	out := make([]Type, 0, ft.NumOut())
	for _, ret := range ft.OutSlice() {
		out = append(out, toRType(ret))
	}
	mt := FuncOf(in, out, ft.IsVariadic())
	m.Type = mt
	fn := &methodExpr{
		makeFuncCtxt: makeFuncCtxt{fn: uintptr(t.textOff(p.Tfn)), impl: runMethodExpr},
		ftyp:         (*funcType)(unsafe.Pointer(mt.(*rtype))),
		rcvr:         &t.t,
		ifn:          t.textOff(p.Ifn),
		mtyp:         ft,
	}
	m.Func = Value{&mt.(*rtype).t, unsafe.Pointer(fn), flag(Func)}
	m.Index = i
	return m
}

func runMethodExpr(ctxt *makeFuncCtxt, frame unsafe.Pointer, retValid *bool, regs *abi.RegArgs) {
	forwardRecover(ctxt.fn, abi.FuncPCABI0(methodValueCall))
	c := (*methodExpr)(unsafe.Pointer(ctxt))
	_, _, abid := funcLayout(c.ftyp, nil)
	methodFrameType, _, methodABI := funcLayout(c.mtyp, c.rcvr)
	methodFrame := unsafe_New(methodFrameType)

	rcvr := unsafe_New(c.rcvr)
	if c.rcvr.Size() > 0 {
		typedmemmove(c.rcvr, rcvr, frame)
	}
	storeRcvr(Value{c.rcvr, rcvr, flagIndir | flag(c.rcvr.Kind())}, methodFrame)
	for i, t := range c.mtyp.InSlice() {
		if t.Size() > 0 {
			from, to := abid.call.stepsForValue(i + 1)[0], methodABI.call.stepsForValue(i + 1)[0]
			typedmemmove(t, add(methodFrame, to.stkOff, "parameter"), add(frame, from.stkOff, "parameter"))
		}
	}
	size := methodFrameType.Size()
	call(methodFrameType, unsafe.Pointer(&c.ifn), methodFrame, uint32(size), uint32(methodABI.retOffset), uint32(size), regs)
	if n := size - methodABI.retOffset; n > 0 {
		memmove(add(frame, abid.retOffset, "results"), add(methodFrame, methodABI.retOffset, "results"), n)
	}
	*retValid = true
}
