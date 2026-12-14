package abi

// Intrinsics of gc. They matter only to escape analysis.

func EscapeNonString[T any](v T) {}

