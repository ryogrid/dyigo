# O3.2 `x.f = append(x.f, v)` stores only the length

Status: reviewed (see "Review" at the end), being built. Item 2 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 01 #37.

## Now

```go
p.items = append(p.items, v)
```

is an `Append { dst: t2, slice: p.items, ... }` followed by `Assign(Some(p.items), Var t2)`. The assignment stores the whole slice,
pointer, length and capacity, into memory that is not in the frame, so it has a write barrier: a test of the flag and, while the
collector marks, a call. On every append, also when the array did not grow and only the length changed. gc's `state.append` with
`inplace` (cmd/compile/internal/ssagen/ssa.go): for a statement `s = append(s, ...)` where `s` is not in a register, it stores only the
new length when there was room, and pointer and capacity (with the barrier) only on the path that called `growslice`.

goopg appends to fields everywhere (operators collecting rows, builders of plans).

## Idea

In the emitter, like `store_resliced` (which already does this for `s = s[:n]`): when an `Append` is followed directly (`At` between
allowed) by `Assign(Some(P), Var t2)`, where `t2` is the destination of the `Append` and used nowhere else, and `P` is the same place
as the slice operand of the `Append` (same variable, field path, dereference; `same` of `store_resliced`), and `P` is not in the frame:

- the `Append` computes the address of `P` once, loads the slice from it, and keeps the address for the stores;
- it evaluates the elements, then stores the header and only then the elements, as gc does (ssa.go `append`): on the path without growth
  the new length into `P.len` (a plain store: lengths are no pointers); on the path with `growslice` the new pointer (with its barrier,
  `Dst::Memory`, since the old pointer must be shaded), the capacity and the length. Storing the header first matters when an element
  overlaps `P` itself (`a[0].s = append(a[0].s, T{s: y})`): with the elements first and only the length after, `P` could become an
  inconsistent slice; with gc's order it is at least a consistent one, as with gc;
- the first array on the stack (`mem == Stack` or `Caller`, which escape analysis can give when `P` is reached through a pointer) is not
  used: that path does not go through `growslice`, and gc does not mix the two either;
- the `Assign` emits nothing. It is recognised as in `make_copy` (design/o2/07), so that lifetimes and temporaries of both statements are
  kept.

Not in functions that call `runtime.GC` (`self.f.dead`): there the elements are evaluated after `growslice`, and an element that reads
`P` or panics would see or leave the new header. The assignment keeps its own path also when it stores by words (`word_of_field`) or
volatile.

**Order.** The elements of `append` are evaluated before the stores; calls among them are hoisted by the lowering before the `Append`.
Between the load of `P` and the stores, nothing else runs, so `P` cannot change in between, as with gc. Panics of the address (a nil
pointer, an index) happen once, in the `Append`.

**Places.** `P` must be a place whose address the `same` test of `store_resliced` accepts (variables, globals, fields, dereferences and
indexing of the same expressions; no calls), and not in the frame: slices in the frame keep the plain assignment, which costs nothing.
A slice variable that escaped to the heap is not in the frame and benefits as well.

`m[k] = append(m[k], v)` (O3.1) ends with `Assign(*slot, t2)`, so it gets the same treatment.

## Tests

tests/diff: appends to a field of a pointer, to a global, to an element of a slice of slices, to `*q`, with and without growth, of several
elements and of a spread, in a loop; through a pointer to a local whose append could use a stack array; the overlap `a[0].s =
append(a[0].s, T{s: y})` with `y` nil and not; a function that calls `runtime.GC` with `p.s = append(p.s, cap(p.s))` and a recovered panic
in an element; `a[i].f = append(a[i].f, g())` with `i` out of range and a nil `q`; `struct{}` elements, a named slice type, a captured
variable, a map of slices; under `DYIGO_GCSTRESS=1` with pointers in the elements. Forms not changed: `x.f = append(y.f, v)`, `x.f =
append(x.f[:1], v)`, a local slice. IR checks: no barrier test on the path without growth, `rt_gcwb2` on the path with. The test suites;
instructions of goopg.

## A difference from gc

In the overlapping case with `y` nil, gc gives `len(a[0].s) == 0`: it stores the header first, and the element overwrites it with `y`.
The specification stores the result of `append`, length 1. dyigo does that for slices in the frame (the case of the test, where `a` does not
escape), and gc's result for slices in memory, where it now stores the header first as gc does. Both are consistent slices.

## Review

An agent reviewed the first version. Taken in: the path of the first array on the stack does not reach `growslice` and would have left
pointer and capacity unwritten; the elements were to be stored before the length, which can leave an overlapping `P` inconsistent; in
functions that call `runtime.GC` the elements are evaluated after `growslice`; the address of `P` once. It counted about 1130 assignments
of appends to fields and elements in goopg, and expects 1 to 3 cycles saved per append without growth.
