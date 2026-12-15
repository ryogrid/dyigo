# O2.2 What calls of the runtime do to memory

Status: reviewed (see "Review" at the end), being built. Part of "O2 Optimisations at the level of Go" in TODO.md. Section 11 (function attribute inference,
side-effect analysis) and 6 (redundant pure function call elimination) of design/go-appricable-optimization-methods.md.

## Now

Generated code calls functions of the runtime for maps, allocation and conversions. They are Go functions of packages `runtime` and
`internal/runtime/maps`, compiled by dyigo like any other, but other modules only see their declarations, since functions of the
runtime are never imported into other modules (design/03, "Package runtime gets less"). LLVM therefore assumes that each such call
reads and writes all memory and that its result may alias anything:

- `v := m[k]; ...; w := m[k]` does two lookups, and a lookup in a loop is never moved out of it, even if nothing writes in between;
- after `p := &T{...}` (a call of `mallocgc...`), loads of other memory made before the call are made again, and stores to `*p` are
  assumed to change what other pointers point to.

TODO.md lists the latter as open: "Allocation functions are Go code now: LLVM does not know that their results alias nothing".

## Idea

dyigo knows what these functions do, and LLVM does not: put that knowledge on the *calls* as attributes. LLVM then removes and moves
calls and loads by itself (EarlyCSE, GVN, LICM, DSE). No other change of the code.

### The rule

Every Go call is `nounwind`, and a panic runs deferred functions *inside* the panicking call (crates/rt/src/panic.rs), which may read
anything. So a runtime function that can panic must at least `read` all memory, or a store in front of it may be deleted
(crates/emit/src/runtime.rs already says so for functions of crates/rt). And a pointer store must not be moved across a call in which the
collector can begin to mark, or it would happen after the check of the write barrier flag without the barrier. A call that may read all
memory keeps stores in place. Hence the main attribute:

    memory(read, inaccessiblemem: readwrite)

"reads anything, writes nothing that the program sees". It still lets LLVM keep loaded values across the call and merge identical calls,
which is the point.

**Where.** Only in calls from packages other than `runtime`, `internal/runtime/...`, `runtime/...`, `sync`, `internal/sync`, `unique` and
`weak`. In the runtime itself, allocating can start a collection that writes globals of these packages (`mheap_`, `work`, the pools of
`sync` through `poolcleanup`), which are then not "inaccessible". Elsewhere the program cannot see that state. One exception is accepted:
`mallocgc` reads `runtime.MemProfileRate`, which programs write; with `read` the stores stay where they are, and only a value loaded from it
before an allocation could be reused after it, which the allocation does not change.

### Map lookups

`runtime.mapaccess1`, `mapaccess2` and their `_fast32`, `_fast64`, `_faststr` variants (`Emit::map_call`): `memory(read)`. They read the
map and the hash seed and write nothing (the hash of a NaN key draws a random number from state of the M, which the program cannot see).
All keys, also those with interfaces: without `willreturn`, LLVM 18 does not delete a call whose result is unused, so the panic for an
unhashable key stays. Two identical lookups with no possible write in between become one. Writes to maps are calls of `mapassign` and
the like, without attributes. `nonnull` on the result of `mapaccess1`.

Lookups are rarely moved out of loops: LICM needs the whole loop to be free of writes, and a call that need not return must run in each
round anyway. Expect mostly merged lookups in straight code, as `if _, ok := m[k]; ok { v := m[k] ... }`.

### Allocations

`newobject`, `mallocgc*` (all variants of `Emit::allocate`), `makeslice` (except the one in `extend_slice`, which exists to panic),
`makemap_small`, `makechan`: the rule, and `noalias` and `nonnull` on the result. Tiny objects share a block but not their bytes, so
`noalias` holds for them. `makeslice` returns `&zerobase` when the capacity times the size of an element is 0; nothing is loaded or stored
through such a slice, and Go allows zero-size objects to compare equal to anything, as `noalias` may then make them do.

`growslice` (the slow path of `append`): the rule. It copies the old array into new memory.

`convT*`, `convTstring`, `convTslice`: the rule, without `noalias` (they can return static data).

### Others

- `typedslicecopy`, `memclrHasPointers`, `slicebytetostring`, `intstring`, `stringtoslicebyte`, `stringtoslicerune`, `slicerunetostring`,
  `concatstring*`: `memory(read, argmem: readwrite, inaccessiblemem: readwrite)`: they also write through their pointer arguments.
- `wbMove`, `wbZero` (the cold path of barriers for big values): the rule.
- `rtItab`: `memory(read, argmem: readwrite, inaccessiblemem: readwrite)`; its cache is the global passed as argument.
- `runtime.rand`: the rule. `typehash`, `memhash`: `memory(read)`.
- Already declared with attributes: `rt_eq`, `rt_iface_eq`, `rt_strcmp`, `memcmp`, `rt_decode_rune`.

## Where in the code

Call-site attributes, written by a helper that returns nothing in the packages listed above. Declarations stay as they are.

## Tests

- tests/diff: maps read twice with a write between them, in loops, through other pointers; lookups whose result is unused; writes
  through a pointer to an element just allocated, next to loads of other objects; `defer`/`recover` around a panicking `make([]T, n)`,
  `append` and a map key of a struct with an interface holding a slice, with stores before and after, also in generic functions;
  pointer stores into old objects next to allocations, in branches; all also under `DYIGO_GCSTRESS=1`.
- The tests of package runtime on maps (`TestConcurrentMap*`, map_test.go) and memory profiles.
- The test suites, as for any change.
- Instruction counts of goopg (TPC-H, `pgbench -S`).

## Review

An agent reviewed the first version against the code. Taken in: `makeslice` can panic recoverably, so `memory(inaccessiblemem:
readwrite)` alone would let DSE delete a store before it; the runtime's own allocations write globals of its packages; a pointer store
moved across an allocation could miss the write barrier; LLVM 18 does not delete calls without `willreturn`, so lookups with interface
keys need no exception; more calls of the runtime with safe attributes (`growslice`, conversions, copies, barriers, `rtItab`).
