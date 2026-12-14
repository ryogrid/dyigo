# 02. Front end

## Syntax

A port of `cmd/compile/internal/syntax`: scanner with automatic semicolon
insertion, recursive-descent parser, `//go:` directives kept with their
declarations, `//line` support. Error text follows the oracle because tests match
it. Nodes have stable ids; the checker records facts in tables indexed by id
rather than mutating the tree.

## Types

The checker uses handles into tables where types2 uses pointers, and the structural
`identical` of types2: interfaces are compared by computed type set, generic
signatures modulo renaming of type parameters, and aliases are kept for messages
(`types2/predicates.go`). Types are interned, so that identity is index equality,
only in the lowering to TIR, where they are complete, concrete and free of
aliases.

Checking follows `types2` file by file: collect objects, resolve declarations
with cycle detection (grey/black colouring), check bodies afterwards, then
compute initialisation order. Recorded per expression: type, mode, constant
value, implicit conversions, selections, instantiations.

## Constants

Integers are arbitrary precision. Floats are rationals while small and switch to
high-precision floats as `go/constant` does, with the same limits and overflow
errors (512-bit integers).

## Generics

Constraint type sets, core types, unification and inference are ported from
`typeset.go`, `unify.go` and `infer.go`. Instantiation at code generation is full
monomorphisation (D7), keyed by generic object plus interned type arguments.

Two consequences need care:

- instantiated type names must match gc's format, since they are visible through
  `reflect` and `%T`;
- function-local types declared in generic code are distinct per instantiation.

## New in 1.27

Easy to miss when working from older knowledge of Go:

- **generic methods**: a method may declare its own type parameters; such
  methods never satisfy interface methods (interfaces cannot declare them);
- **promoted fields as keys in struct literals**;
- extended assignability of generic function values to typed destinations.

`new(expr)` arrived in 1.26. All features are gated on the language version from
`go.mod` or `//go:build`, as in `version.go`, including the per-iteration loop
variables that begin with 1.22.

## Implementation

`crates/types2` has one module per file of the oracle, with the same function
names, so that the two can be read side by side and updated together. All
packages of a program share one `Checker`; packages are checked in dependency
order. Checks that gc makes outside types2 are in `crates/gccheck` (directives,
linknames, anonymous interface cycles, incomplete types, limits of types and stack
frames), `crates/syntax/src/branches.rs` (labels and branches) and the driver (duplicate
suppression, notes on language versions). The size of stack frames is only an
estimate: it counts the large temporaries that gc's walk would create. The state of conformance is recorded in `TODO.md`.
