# L3 `noundef` on parameters, results and loads

Status: reviewed; built as described under "Review". Item 3 of "L" in TODO.md, from survey/llvm-hint-and-options (A2).

## Now

No parameter, result or load that dyigo emits carries `noundef` or `!noundef`. LLVM 18 therefore cannot rule out poison in values
that come from outside a function. The survey's probe shows two effects:
- loop unswitching on a parameter adds a `freeze`;
- `a && b` on comparisons stays a `select` and does not become an `and`.

Many other folds check `isGuaranteedNotToBePoison` in the same way. Go has no undefined values. Every variable is zeroed and every
value is computed.

## Where values can be undefined in dyigo's IR

- **The `nest` context** is passed as `poison` when the callee needs none (`line` in crates/emit/src/lib.rs).
- **Words packed from a struct.** Structs passed or returned as words (`packed`, for structs whose fields share words) are built by
  `reinterpret`: the value is stored as its LLVM struct type and loaded as `{i64, ...}`. Padding bytes in such a word are undef, so
  the word is partly undef.
- **Aggregates** built with `insertvalue` from `poison` (several results) have every field filled.
- **Racy reads**, which Go's memory model allows, are undef in LLVM's model. This is true today already, and `noundef` changes
  nothing for values that are not passed on.

## Design

**Parameters.**
- In the declaration (`decl` in `Emit::func`) and the definition of every Go function, each parameter gets `noundef` unless its type
  is `packed`.
- `nest` never gets it.
- Large values passed by address (`ptr noalias nocapture readonly`) get it too: the pointer is always defined.

**Results.** The result gets `noundef` when no result is `packed`. For several results this covers the aggregate. Results returned
through out-pointers are memory and are not affected.

**Loads.** The loads of lengths and capacities that carry `!range` (`lib.rs`, the loads of slice and string words) also get
`!noundef !{}`.

**Not covered.**
- **Functions that dyigo does not compile from Go:** C functions, assembly, the Rust runtime (`rt_*`), the thunks and wrappers in
  `calls.rs`. LLVM infers for definitions it sees, and the others stay as they are.

**A switch for finding faults.** `DYIGO_NO_NOUNDEF` leaves all of it out, so that a miscompilation can be traced to this change.

## Measures

1. ck2, the std ratchet, tests/diff (all at -O0 and optimized).
2. The number of `freeze` instructions in the optimized modules of goopg, before and after.
3. goopg: `pgbench -S`, TPC-H, text size.

## Review

An agent reviewed the design. It found no way for undef or poison to reach a non-packed parameter, a result or a `!range` load in
code written in plain Go. It checked:
- composite literals, allocations, named results and `Storage::Caller`;
- division, shifts and float-to-int conversion;
- phis, O5.5 and O5.6, and the late passes.

It found two holes, and both are now in the design:

1. **Padding read through `unsafe`.** A struct copy stores an LLVM aggregate, whose padding bytes are undef. A program that then reads
   the struct as `*(*uint64)(unsafe.Pointer(&s))` gets an i64 that is partly undef. Passing it to a `noundef` parameter is UB, where
   today it is only an unspecified value.

   Go does not specify padding either, and gc zeroes it in practice. LLVM 18 did not exploit this in the probes. Racy values are in
   the same position: one that is passed on becomes UB in LLVM's model, though LLVM cannot detect the race.

   **Accepted:** the same assumption that the `!range` loads already make.
2. **`decl` is also used for external functions.** `noundef` is added only for functions with a Go body in TIR. Assembly and C
   functions do not get it.

**The measures** also include:
- tests/diff cases for packed round trips, packed parameters that are not read, and results that come back through a recover;
- counts of `freeze` and `select` in the optimized modules.

-O0 tests nothing here, since no optimization looks at the attributes.

**Left for later.** Two suggestions are not part of this item:
- `nonnull dereferenceable(size) align 8` on parameters passed by address;
- making packed words defined (zeroing the alloca in `reinterpret`), so that packed values could get `noundef` too.

## Results

- **Building it.** A first build put `noundef` on functions whose results all go through out-pointers (LLVM type `void`), which the
  verifier rejects. Those are now left out.
- **Tests.**
  - ck2 passes, except the known `issue32477` under stress.
  - tests/diff/noundef.go (packed round trips, an unread packed parameter, a flag in a loop, `&&` of comparisons, results through a
    recover, several results) gives the same output as gc, optimized and at -O0.
- **goopg.**
  - Text: 5.6 KB smaller.
  - `pgbench -S`: 650.9 → 650.5 k instructions per transaction; cycles 1 016 → 1 024 k, within the noise.
  - TPC-H geometric means: 1.01 and 1.00.

  Neutral.
