package abi

// The original has this function in assembly, with its address.

func FuncPCTestFn() {}

var FuncPCTestFnAddr = FuncPCABIInternal(FuncPCTestFn)

//go:noinline
func FuncPCTest() uintptr {
	return FuncPCABI0(FuncPCTestFn)
}
