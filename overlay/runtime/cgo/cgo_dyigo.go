// Package cgo contains what programs using cgo need besides package runtime.
// The C functions that the code made by cmd/cgo calls are in crates/rt/src/cgo.rs.
package cgo

import (
	"internal/runtime/sys"
	_ "unsafe"
)

// Incomplete is used specifically for the semantics of incomplete C types.
type Incomplete struct {
	_ sys.NotInHeap
}

//go:linkname _runtime_cgo_panic_internal runtime._cgo_panic_internal
func _runtime_cgo_panic_internal(p *byte)

// _cgo_panic is called by C code as crosscall2(_cgo_panic, &message, sizeof message),
// see callbacks.go of the oracle.
//
//go:linkname _cgo_panic _cgo_panic
//go:cgo_export_static _cgo_panic
//go:cgo_export_dynamic _cgo_panic
func _cgo_panic(a *struct{ cstr *byte }) {
	_runtime_cgo_panic_internal(a.cstr)
}
