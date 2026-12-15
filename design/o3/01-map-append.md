# O3.1 `m[k] = append(m[k], v)` with one lookup

Status: reviewed (see "Review" at the end), built. Item 1 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 01 #4.

## Now

The lowering makes of `m[k] = append(m[k], v...)`:

```
MapGet { dst: t, ok: None, map: m, key: k }        ; runtime.mapaccess1*: hash, probe, copy of the slice header
... statements for the other arguments (calls are hoisted)
Append { dst: t2, slice: Var t, elems / spread }
MapSet { map: m, key: k, value: Var t2 }           ; runtime.mapassign*: hash, probe again, store with barrier
```

Two hashes and probes of the same key. gc recognises the assignment (`walkAssign` and `order.stmt` for `OAS` in
cmd/compile/internal/walk): it evaluates the other arguments first, then calls `mapassign` once and appends to the slot it returns,
`*slot = append(*slot, v...)`. goopg has 48 such statements (grouping rows, building indexes).

## Idea

In the lowering, as gc does in order and walk: an assignment `X[K] = append(X[K], args...)` with one left and one right side, where `X` is
a map, `X` is the same safe expression on both sides (a variable, or fields and dereferences of one: `same_safe`, as for the idioms of
clearing in design/o2/08) and `K` is the same safe expression or the same constant, becomes

```
m := X; k := K                                   ; temporaries, in this order
a1 := arg1; ...                                  ; the other arguments, each evaluated into a temporary (or the spread operand)
MapSlot { dst: p, map: m, key: k }               ; runtime.mapassign*: the slot, the key added if missing
Append { dst: t2, slice: *p, elems: a1..., spread }
Assign(*p, t2)                                   ; with its write barrier
```

**Order of evaluation, as gc.** Everything that can panic or read the map is evaluated before `mapassign`: a panic in an argument (an index
out of range, a nil dereference, a division by zero, a bad slice) leaves the map without the key, and an argument that reads the map
(`len(m)`) sees it without the key. `m[k]` is read after the arguments, which the specification allows (it orders only calls, method calls
and receives), and which gc does too: a call among the arguments that sets or deletes `m[k]` gives the same result in both compilers.
`growslice` can still panic after `mapassign` (a length that overflows), which leaves the key in the map, as in gc. A nil map panics in
`mapassign`, after the arguments, as in gc.

Not transformed: multiple assignments, `append(m[k][:0], v)` (the first argument is not `m[k]`), `append(m[k], make([]T, n)...)` (its own
form, `Extend`), different maps or keys. The slot is a pointer into the map that lives across the allocation of `growslice`; the map does not
move, and stacks are scanned conservatively.

## Tests

tests/diff/mapappend.go: new and existing keys, string, int, struct, float (NaN) and interface (unhashable) keys, several values, a spread,
no values, arguments that panic in four ways, an argument that reads the map, calls between that set, delete and grow, a nil map with and
without a panicking argument, a map in a field of a pointer, a map of slices of pointers with collections, empty structs; forms that are not
transformed. The test suites; instructions of goopg.

## Review

An agent reviewed the first version, which recognised the statements in the emitter. That version moved `mapassign` before the evaluation
of the arguments, which are expressions inside `Append` and can panic or read the map: the key would have been added before a panic, and
`len(m)` would have seen it. It also matched only plain variables, which misses the hash joins of goopg (`o.lazyHash[key]`). Following its
advice, the recognition moved to the lowering, as in gc, where the order is right by construction and field paths match.
