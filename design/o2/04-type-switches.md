# O2.4 Type switches by binary search

Status: reviewed (see "Review" at the end), being built. Part of "O2 Optimisations at the level of Go" in TODO.md. Section 3 of
design/go-appricable-optimization-methods.md (type assertion / type switch simplification).

## Now

The lowering (`Lower::type_switch`, crates/lower/src/stmt.rs) turns

```go
switch v := x.(type) {
case *A: ...
case *B, C: ...
case fmt.Stringer: ...
case nil: ...
}
```

into one test per type, in the order of the source:

```
if TypeIs(x, *A) { goto L0 }
if TypeIs(x, *B) { goto L1 }
if TypeIs(x, C) { goto L1 }
if TypeIs(x, fmt.Stringer) { goto L2 }
if IsNil(x) { goto L3 }
goto default / break
```

For a concrete type, `TypeIs` loads the type word of `x` (through the itab for a non-empty interface) and compares it with the
descriptor: cheap, but a switch with 40 cases makes 20 comparisons on average, and interpreters, such as the evaluation of expressions in
goopg, switch over dozens of node types. gc searches a run of concrete cases by the hash of the type (`binarySearch` in
cmd/compile/internal/walk/switch.go) and compares the descriptor only at the end.

## Idea

In the emitter (`Emit::stmts`): a run of at least 5 consecutive statements `If(TypeIs(Var x, T), [Goto(L)], [])` with the same variable
`x` and concrete types `T` (a `Label` or anything else ends the run) becomes

```
if x has no dynamic type: go on after the run      ; nil matches no concrete type
h = the hash of the dynamic type                    ; i32 at offset 16 of the type (not of the itab: see below)
k = (h >> s) & (2^b - 1)                            ; s and b chosen at compile time so that k differs for all hashes, if possible
switch k, label %after [ k(T) -> %bucket ... ]      ; a jump table; without such s and b: switch on h
bucket: w = type of x; if w == rtype(T1) goto L1; if w == rtype(T2) goto L2; ...; go on after the run
after: the statements after the run
```

`s` and `b` are found as gc does (`tryJumpTable` in cmd/compile/internal/walk/switch.go): the smallest `b` from `ceil(log2 n)` up to
`ceil(log2 n) + 2` and any shift `s` for which the bits differ. Otherwise LLVM gets the full hashes and makes a binary search.

**Order.** Go tests the cases in the order of the source; the first that matches wins. Distinct types have distinct descriptors (types
are interned, `rtypes` is keyed by them) and so can only match one at a time. But the same type can appear twice in a run, after the
instantiation of a generic function: `case P: ...; case string:` with `P = string`. So the types of a bucket are compared in the order of
the source, and a type that appeared earlier in the run is left out. The same type has the same hash and lands in the same bucket, so
this keeps the order where it matters. Interface types and `nil` end a run, as with gc.

The hash is the one in the descriptors and itabs that dyigo emits (`emit_rtype`, `itab`), computed by the same `type_hash`. Descriptors
made at run time by reflect have hashes of their own scheme, but they are never `==` to a descriptor of the program, so a hit on the hash
is always followed by a comparison of pointers that fails, as now.

**Not the itab.** The review proposed to read the hash from the itab of a non-empty interface, as gc does, which saves a load. But
itabs that the runtime makes (`getitab`) have hash 0: gc makes all itabs that type switches need statically, dyigo does not. The first
build did it and failed `go/ast`; the hash comes from the type.

**Lifetimes.** `Emit::stmts` starts and ends lifetimes of variables at statements (`ranges`). None can start at a test (they start at
statements that set the variable), and the tests read only `x`, an interface, which has no range (only big variables have). The run
emits the `end`s of its statements at `%after` all the same.

## Where

`Emit::stmts`: look ahead for a run at each statement; emit it as above and skip its statements. The labels are those of `Goto`
(`L{l}.go`). Nothing else changes, so the lowering, the escape analysis and the lifetimes, which see the same statements, are not
affected. Positions: that of the first statement of the run.

## Tests

- tests/diff: switches with 4, 5 and 60 concrete cases, the example of the spec with a type parameter (`case P:` before `case string:`
  and `case []P:` before `case []byte:`), `case P, string` in one clause, nil in empty and non-empty interfaces without a nil case, local
  types with the same name in two functions and two instances, a switch in an inlined function and in a range-over-func body; with interface cases and `nil` between runs, with cases that list several types,
  on empty and non-empty interfaces, with a default, with types of other packages and of generic instances, and with a value
  whose type comes from reflect; compared with gc.
- An IR check: the 60-case switch has a `switch i32`. A debug variable that makes all hashes collide (for the switch only) runs the tests
  with every type in one bucket.
- The test suites; instruction counts of goopg.

## Review

An agent reviewed the first version. Taken in: the same type can be in a run twice after instantiation, so order within a bucket and
duplicates must be handled (LLVM also rejects a `switch` with a repeated value); lifetimes of skipped statements; the hash of the itab
saves a load; a jump table as gc makes; a threshold of 5. Noted for later: with a profile, all type switch tests are weighted as cold
today (`branch_weights` sees no position in `[Goto]`); the hottest case could be tested before the switch.
