# 02. Front end

## Syntax

A port of `cmd/compile/internal/syntax`: scanner with automatic semicolon
insertion, recursive-descent parser, `//go:` directives kept with their
declarations, `//line` support. Error text follows the oracle because tests match
it. Nodes have stable ids; the checker records facts in tables indexed by id
rather than mutating the tree.

## Types

The M1 checker interns types, so identity is index equality. That does not survive
the port: interfaces are compared by computed type set, generic signatures modulo
renaming of type parameters, and aliases must be kept for messages
(`types2/predicates.go`). The M2 checker therefore uses the structural
`identical` of types2, and types are interned only when lowering to TIR, where
they are complete, concrete and free of aliases.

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

## Order of work

M1 checks a useful subset and reports unknown features as *unsupported*. It still
accepts some invalid programs (24 of the 524 plain `errorcheck` tests, mostly
about directives, size limits and rarer rules). M2 replaces it with the systematic port, measured by
`internal/types/testdata` and the `errorcheck` tests.
