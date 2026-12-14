package cgo

import "internal/runtime/sys"

// From cgo.go, which is excluded without cgo.

// Incomplete is used specifically for the semantics of incomplete C types.
type Incomplete struct {
	_ sys.NotInHeap
}
