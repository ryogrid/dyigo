# O3.3 Objects just allocated are known to be zero

Status: dropped after review: the expected gain is about nil (see "Review"). Item 3 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 02 #17–18.

## Now

`Dst::New` (crates/emit/src/barrier.rs) marks stores into memory that was just allocated and is still zero: a store of zero needs no
code, and a store of a pointer needs only the half of the barrier that shades the new pointer (`rt_gcwb1`), not the one that shades the
old value, which is nil. It is used for the parts of a literal (`&T{a: x}`), boxing into interfaces, closures and the like, within one
expression. After

```go
n := new(Node)
n.left = l
n.right = r
n.count = 0
```

each assignment is a store to `Memory`: two pointer stores whose barrier, while the collector marks, shades the old value and the new
(`rt_gcwb2`), and the store of 0 emitted. gc drops the shade of the old value for new objects (`needWBdst` in ssa/writebarrier.go), keeps
that of the new value, and drops zero stores only directly after the allocation (generic.rules).

## Idea

In the emitter, keep the set of variables that hold the address of an object allocated in this function since the last point where the
collector or another goroutine could run, with the parts already written:

- `Declare(v, New(x))` or `Declare(v, Addr of a literal)` with `mem == Heap`, or the result of `new` in a temporary assigned to `v`, makes
  `v` fresh, with the parts written by the initialiser noted (by offset and size; all of them for a literal that `fill` writes completely).
- A store `Assign(Some(place), e)` whose place is `Field`s of `Deref(Var v)` (or `Var v` itself as `*v`), with `v` fresh:
  - if `e` is zero and the part has not been written since the allocation, nothing is emitted;
  - otherwise the store uses `Dst::New` if the part has not been written yet (old value nil), `Dst::Memory` if it has; the part is noted
    as written.
- Anything else ends freshness of all variables: a statement other than `At`, `Declare` and `Assign` whose expressions contain no calls and
  no allocations, any label (control flow joins), and the end of the list of statements. Assignments to `v` itself end the freshness of `v`.
  So freshness lasts only within straight code without safepoints, as in gc.

**Why the half barrier is enough.** Until a safepoint, the object is reachable only from this goroutine (its address is in `v`, a
variable that is not by reference: other goroutines can only learn the address through a store, which is an `Assign` of `v` somewhere,
ending freshness... see below) and was zero at allocation. The barrier shades the old value, nil, and the new pointer; dropping the shade
of nil changes nothing. This is exactly what `Dst::New` does today within literals.

**Escaping in the meantime.** `n.self = n`, or storing `n` into a global, makes the object reachable elsewhere, but no other goroutine can
run until the next safepoint, which ends freshness. Within the same goroutine, a store through another pointer that aliases `n` (it can
only have got `n` from `v`) is a store of `Memory` kind that keeps its full barrier; it would make a part non-zero without the set knowing.
So any `Assign` whose place is not rooted at a fresh variable ends the freshness of all variables whose address the statement's value or
place could involve: simplest, of all fresh variables.

## Tests

tests/diff: objects built field by field after `new` and `&T{}`, with pointers, strings, slices and interfaces, zero stores before and after
non-zero ones, a store through an alias (`p := n; p.x = 1; n.x = 0`), a call between (freshness ends), stores in branches, a loop; under
`DYIGO_GCSTRESS=1` and `GODEBUG=gccheckmark=1`, which checks that the collector marked everything reachable. IR check: `rt_gcwb1` instead of
`rt_gcwb2` and no store of the zero. The test suites; instructions of goopg.

## Review

An agent reviewed the design. It found the main conclusions right (the shade of the old value can go, that of the new value must stay,
zero stores can go) and corrected the text: gc does not drop the whole barrier for new objects, only the shade of the old value; and the
reason the old value is nil is not that no other goroutine runs (other Ps do), but that the flag of the barrier only changes while this
goroutine is stopped, and that publishing the object takes a store or a call, which ends freshness. It also found that freshness must
belong to the object, not to the variable (copies of the pointer), that only places of the form fields of `*v` qualify, and that "no
calls" must be checked on the emitted code, since many expressions call the runtime without a call in TIR.

**Why it is not built.** The fast path, when the collector does not mark, is the same flag test and store for `Dst::New` and `Memory`;
only the slow path while marking changes, from `rt_gcwb2` to `rt_gcwb1`. What remains are explicit stores of zero after an allocation,
which are rare: in goopg, 46 of 742 allocations by `new` or `&T{}` are followed by stores to fields, 55 stores in all, mostly of non-zero
integers. The simpler variants the review named (folding such stores into the literal, `allockind("alloc,zeroed")` on the allocation
functions, which crashed LLVM 18 before) are noted, not built.
