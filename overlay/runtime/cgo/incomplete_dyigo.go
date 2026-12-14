package cgo

import "internal/runtime/sys"

// Incomplete is used specifically for the semantics of incomplete C types.
// It is declared here because dyigo has no cgo yet.
type Incomplete struct {
	_ sys.NotInHeap
}
