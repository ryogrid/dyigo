# O2.7 No zeroing of memory that is overwritten at once

Status: reviewed (see "Review" at the end), being built. Item 7 of "O2 Optimisations at the level of Go" in TODO.md; section 7 of
design/go-appricable-optimization-methods.md (redundant zero-initialization elimination).

## Now

```go
m := make([]T, n)
copy(m, s)
```

allocates `n` zeroed elements (`runtime.makeslice` → `mallocgc(..., needzero=true)`) and then copies `s` over them. For elements without
pointers the zeroing is wasted for all copied bytes. gc recognises the pair in `orderMakeSliceCopy` (cmd/compile/internal/walk/order.go)
and calls `runtime.makeslicecopy(et, tolen, fromlen, from)`, which allocates without zeroing, copies, and zeroes only a tail that
`from` does not cover. For elements with pointers it zeroes (the collector may scan the memory) and copies with barriers.
dyigo compiles the runtime's `makeslicecopy` but never calls it. LLVM cannot do this: it does not know that `makeslice` zeroes, and
the allocation must not be uninitialised memory for the collector anyway.

The common idioms are `b := make([]byte, len(s)); copy(b, s)` for a copy of a string or slice, and the same with `[]T`.

## Idea

In the emitter, for statements in a row (statements `At` between them allowed). The lowering makes the slice in a temporary `t` and
declares or assigns the variable from it:

```
MakeSlice { dst: t, len: x, cap: x', mem: Heap }      where x' is the same as x (make without capacity)
Declare(m, Var t) or Assign(Some(Var m), Var t)       (absent when the copy names t itself)
Copy { dst: d, to: Var m, from: s }                   where s is not m or t and the element types are the same (or s is a string for []byte)
```

emit `t = runtime.makeslicecopy(rt(elem), x, len(s), ptr(s))` as `{p, x, x}` into the temporary (`set_dst`), then the `Declare` or
`Assign` of `m` as usual (`stmt`), and for the `Copy` only `d = min(x, len(s))`. Conditions, as in gc:

- `s` is a variable other than `m` and `t`, or a constant string: then nothing moves when its evaluation moves to the allocation (an
  expression such as `s[i:j]` could panic before the check of `x`, or read the old `m`);
- the `MakeSlice` has `mem == Heap` (not `Stack`, not `Caller`), and its capacity is the length (the same variable, or equal constants);
- `m` is a variable that is assigned or declared from `t`, or the copy names `t`.

The length goes through `Emit::int`, as in `make_slice`, so lengths of other integer types behave the same; a too large or negative one
panics in `makeslicecopy` with the message of `makeslice`. The call gets the attributes of `makeslice` (design/o2/02). With pointers in
the elements, `makeslicecopy` zeroes and copies with barriers, which is `makeslice` and `typedslicecopy` in one. The destination is new
memory, so it cannot overlap `s`. gc fuses only when the result of `copy` is not used; here the result is computed, so both forms are fused.
`runtime.makeslicecopy` is added to the functions that the lowering keeps for the emitter (`CALLED` in crates/lower/src/link.rs).

Lifetimes and scopes keyed by statements: the three statements go through `stmt` (the `Copy` as a plain assignment of its result), so the
`begin` and `end` lists and the setup of temporaries of each are kept.

**Expected payoff: small.** goopg has about 35 such pairs outside tests, 12 with a variable as source. The saving is one `memclr` of the
new slice. It is a cheap item that gc has; a measurable gain in goopg is not expected.

## Tests

tests/diff: copies of strings and slices with `n` equal to, smaller than and larger than `len(s)` (the tail stays zero), with pointers in
the elements (and under `DYIGO_GCSTRESS=1`), with `n` negative and a `uint64` above MaxInt (the panic), with `s` empty or nil, the
result of `copy`; forms that must not be fused: `copy(m, m)`, `copy(m, s[i:j])` with bad bounds and a bad length (the order of the panics),
a `make` that stays on the stack; `old := m; m = make([]T, len(m)); copy(m, old)`; `m` captured by a closure; the pair in an inlined
function and in a function that calls `runtime.GC`. An IR check that `makeslicecopy` is called.

## Review

An agent reviewed the first version. Taken in: `makeslicecopy` must be kept by the lowering; the source must be a variable or a constant,
as in gc, since an expression would be evaluated earlier; the result goes to the temporary and the usual `Declare`/`Assign`, not straight
to `m`; the statements go through `stmt` for lifetimes and temporaries; `Caller` storage is excluded; lengths of other integer types. It
counted the pairs in goopg (above).
