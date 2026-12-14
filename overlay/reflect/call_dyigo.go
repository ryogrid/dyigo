package reflect

import (
	"internal/abi"
	"unsafe"
)

// Calls of functions with a signature known only at run time need wrappers made
// by the compiler (design/03-codegen.md).

func call(stackArgsType *abi.Type, f, stackArgs unsafe.Pointer, stackArgsSize, stackRetOffset, frameSize uint32, regArgs *abi.RegArgs) {
	panic("reflect: Value.Call is not implemented")
}

func makeFuncStub() { panic("reflect: calling a function made by MakeFunc is not implemented") }

func methodValueCall() {
	panic("reflect: calling a method value made by reflection is not implemented")
}
