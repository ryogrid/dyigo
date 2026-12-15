# O2.8 Idioms of clearing

Status: reviewed (see "Review" at the end), being built. Item 8 of "O2 Optimisations at the level of Go" in TODO.md; section 1 of
design/go-appricable-optimization-methods.md (standard library and built-in idiom recognition).

## Now

```go
for k := range m { delete(m, k) }      // empties a map
for i := range s { s[i] = zero }       // clears a slice or array
```

are compiled as written: an iteration over the map with a deletion per key, and a loop of stores. LLVM does not turn the second into
`memset`, not even for bytes: the poll in each round of the loop (design/04, "Stack checks and polls") keeps its pass for idioms from
seeing it, and with pointers each store has a write barrier besides. A vectorised loop remains, polling once per round. Both idioms predate the builtin
`clear` and are common in older code and in the standard library. gc recognises them (`isMapClear`, `arrayRangeClear` in
cmd/compile/internal/walk/range.go) and calls `runtime.mapclear`, or `memclrNoHeapPointers`/`memclrHasPointers`.

## Idea

In the lowering of `range` (`Lower::range`, crates/lower/src/stmt.rs), where the syntax is still at hand, with gc's conditions:

**Maps.** `for k := range m { delete(m, k) }`: a range over a map with a key and no value, the key declared by the loop (`:=`), the body
a single `delete` whose map is the same expression as `m` and whose key is `k`, and `m` an expression without side effects that names the
same map both times (a variable, or fields and dereferences of one: `ir.SameSafeExpr`). And the key type must be reflexive: a NaN key
is never deleted by `delete(m, k)` but would be by `clear`, so keys that are or contain floats, complex numbers or interfaces are left
alone. Then: `Stmt::Clear(m)` (the builtin `clear`, which calls `runtime.mapclear`).

**Slices and arrays.** `for i := range a { a[i] = z }`: a range over a slice, an array or a pointer to an array (not a map) with a key
and no value, the key declared by the loop, the body a single assignment to `a[i]` where `a` is the same safe expression as the ranged one
(for an array or a pointer to it, as in gc, any safe expression of an array of the same length, which allows `range p` with `p[i]`), and
`z` a zero value **of the element type itself**: `nil`, a constant whose value is zero (`0`, `""`, `false`), or a composite literal of an
array or struct type whose elements are all zero values. Not `[]int{}` or `map[K]V{}`, which are not nil; and the type of `z` must be
the element type, since `a[i] = 0` with elements of an interface type stores a non-nil interface.

Then: for a slice, `Stmt::Clear(a)`; for an array or a pointer to an array, `Clear` of a slice of it (`Clear` takes a slice, an array
would be taken for a map), and arrays of length 0 are left alone (a nil pointer to one must not panic). The key variable is not visible
after the loop (`:=`); gc also handles `=` and then sets it to `len-1`, which is left out here.

Payoff: the clearing of 8 KB pages and the like in goopg (storage/page.go, the B-tree, the buffers of the commit log), about 12 loops,
become `memclrNoHeapPointers`. The idiom for maps occurs neither in goopg nor in the standard library outside tests; it is done for
completeness, with little effort. Like gc's `memclr`, the clearing has no poll in it.

One exotic difference that gc has too: a slice whose element type is itself, cleared through a pointer into its own array, could change
`a` during the loop.

## Tests

tests/diff: maps with string, int, struct and float keys, a struct key with a float field, an interface key holding NaN (NaN keys stay;
the result must equal gc's), a nil map, a generic function over `map[K]int` with `K` float64 and string; a user function named
`delete` (not transformed) and `(delete)(m, k)` (transformed); slices and arrays of ints, of pointers and of structs with pointers
(under `DYIGO_GCSTRESS=1`), a pointer to an array (`range p` with `p[i]`), a nil `*[0]int` (no panic) and a nil `*[4]int` (panics),
an array ranged by value; must stay loops: `[]any` with `= 0`, `""` and `T{}`, `[][]int` with `= []int{}`, `m[k] = 0` over a map, `= 1`,
another slice, a body with more; a labelled loop that a `goto` targets; a file with `//go:build go1.20`. IR checks: `mapclear`,
`memclrHasPointers`, and no loop with `rt_poll` for a `[]byte`. The test suites.

## A difference from gc

For a nil `*[0]int`, gc panics in `for i := range p { p[i] = 0 }`, which runs no round (a nil dereference, from its clearing code);
with another body it does not. dyigo leaves arrays of length 0 alone and does not panic, as the specification says.

## Review

An agent reviewed the first version. Taken in: zero values must have the element type (interfaces), only array and struct literals count
as zero, `Clear` of an array value would be taken for a map, nil pointers to arrays of length 0, the ranged value must not be a map for the
second idiom, reflexivity on the instantiated type, gc's comparison of lengths for arrays. It found that LLVM makes no `memset` of such loops
today because of the poll, which makes the second idiom worth more than expected, and that the first does not occur.
