# O5.1 Attributes of functions for other modules

Status: reviewed; the review changed the plan (see "Review" and "Plan after the review" at the end). Step A is built. Item 1 of "O5" in TODO.md. Catalogue section 11: function attribute inference, side-effect (mod-ref)
analysis.

## Now

- **What LLVM sees.** dyigo emits a program as many LLVM modules, one or more per package, without LTO. A function defined in another
  module is a declaration such as `declare hidden swiftcc {ptr, i64} @"strings.TrimSpace"(ptr nest, ptr, i64) nounwind`.
  - LLVM's `FunctionAttrs` infers `memory(...)`, `nonnull`, `noalias` and the like for definitions. It cannot for declarations, so
    callers in other modules treat each such call as reading and writing all memory.
  - Functions of up to 16 KB of IR text are copied into the modules that use them (`available_externally`, `IMPORT` in
    crates/emit/src/units.rs). LLVM sees those and infers for them; the gap is the larger functions and those of the runtime.
- **The runtime.** Calls of the runtime get their effects at the call site from crates/emit (`Effects`, design/o2/02), so they are
  covered.
- **Measured on goopg.** Of 258 000 static calls to declarations without a body:
  - 159 000 are calls of the runtime, nearly all with effects already (the rest are `gopanic`, `mapassign*` and map iteration, on
    purpose);
  - 50 000 are calls of other Go functions; 48 000 of them have no attribute at all.

  The most frequent: `fmt.Sprintf` (4 300), `fmt.errorf` (3 800), `strings.ToLower$buf` (2 200), `strings.EqualFold` (1 900),
  `strings.TrimSpace`, `strings.Join`, `filepathlite.Clean`, `strconv.FormatInt`/`FormatUint`. Some of these only read memory
  (`EqualFold`, `TrimSpace` returns a substring), others allocate.

## What attributes buy, and what they must not do

- **`memory(none)` or `memory(read)` on a call** lets LLVM:
  - merge two equal calls with no write between them (EarlyCSE, GVN);
  - hoist a call that every iteration executes out of a loop when the loop writes no memory it reads (LICM);
  - keep values in registers across the call (no reload after it);
  - forward a store across the call to a later load.
- **`nonnull` and `noalias` results** fold the nil checks of callers on the result, and let alias analysis separate the new object
  from everything else.
- **No `willreturn`.**
  - Without it LLVM never deletes a call whose result is unused, nor moves one where it might not have run. Most Go functions can
    panic (nil dereference, bounds, conversions, explicit `panic`), and a call that panics must happen.
  - Merging a second call into the first is still right: if the first panics, the second is not reached; if it returns, the second
    would return the same.
  - Hoisting is right only for calls that are guaranteed to execute, which LICM checks.
- **Concurrency.** A function that only reads may read memory that another goroutine writes. Merging two such calls, or hoisting
  one out of a loop, reads once instead of twice.
  - Go's memory model allows this for unsynchronised accesses, as for plain loads (design/o4/07).
  - The loops that wait (`for !done() {}`) keep their compiler barrier on the back edge (R4), which LICM does not cross.
  - Synchronising operations (atomics, locks, channels) count as writes, so functions that use them get no attribute.

## Design

### Effects in TIR

A new analysis in crates/emit (`attributes.rs`) runs once over the program before emission, bottom-up over the components of the
call graph (`tir::scc::components`). It gives each function an effect: `None` (reads and writes no memory except its own
non-escaping variables), `Read` (reads, writes nothing visible), or `Any`.

A function is `Any` if it contains any of:
- **Assignments** to memory that is not a variable of its own on the stack: a target that is `Deref`, `Index` of a slice,
  `Field`/`Index` through those, a `Global`, or a variable with `heap` set.
- **Allocation:** `New`, `Closure` with captures, `SliceLit` and `Concat` on the heap, `ToIface` of a type that is not
  pointer-shaped, conversions between strings and byte or rune slices; `MakeSlice`, `MakeMap`, `MakeChan` and `Append` with
  `Storage::Heap`.
  - Writing to a new object is a write that LLVM would also count. Stack storage is local and does not count.
- **Calls** of a function that is `Any`, through a func value or an interface, of external (C or assembly) functions, `Go`,
  `Defer`, `Recover`, channel operations, `Select`, `Close`, map writes (`MapSet`, `MapSlot`, `MapDelete`, `Clear` of a map),
  `Copy` to memory that is not its own, `Print`, `KeepAlive`, and calls of the runtime whose effect in crates/emit is not `Read`.
- **Synchronisation:** functions of `sync/atomic` and `internal/runtime/atomic`, and `runtime` functions in general (they are
  covered by `Effects`).
- **Package `unsafe` arithmetic** (`PtrAdd`, `UnsafeSlice`, `UnsafeString`) in an assignment target.

Reads otherwise make it `Read`, and a function with neither is `None`.

**Panics and checks** do not change the effect, for the reasons above. This includes `Panic`, the checks that emit inserts, and calls
of the runtime that only panic (`panicIndex`, `goPanic*`, `rt_panic_nil`, `panicdivide`).

**Components of the call graph** start optimistic (`None`) and are iterated to a fixpoint, as `defers.rs` does.

**Results.**
- `nonnull` if every `return` gives `Addr` of something, `New`, a heap `SliceLit`'s pointer (for pointer results only), or a call of a
  function whose result is `nonnull`.
- `noalias` if every return gives a fresh `New` or heap composite that the function does not store anywhere else. Escape analysis
  already knows where each allocation goes; the result is the only escape.

### Emission

- **Declarations get the attributes.** The `decl` strings built in `Emit::func` (and the wrappers and thunks that call through
  `calls.rs`) get them: `memory(none)` or `memory(read)` after `nounwind`, and `nonnull`/`noalias` on the result if it is a single
  pointer (`swiftcc` with one pointer result).
- **Definitions do not.** LLVM infers for them from their bodies, so a mistake in the analysis cannot change code within a function.
- **Imported copies** (`available_externally`) are left as they are; LLVM infers for them as now.
- **The cache of objects** keys on the IR text, so a module is compiled again when the attributes of a callee change.

### Not done

- `willreturn` (above).
- `memory(argmem: read)`: Go passes slices and strings as pointer and length, so many readers would qualify, but TIR does not tell
  which memory a pointer argument reaches after inlining. That is left for a second step, if the first shows gains.
- The `returned` attribute: it does not pay for the work.

## Measures

1. A count, for goopg and the bent programs, of how many functions end up `None`, `Read`, `nonnull` and `noalias`, and of the calls to
   declarations that gain an attribute.
2. goopg's `pgbench -S` and TPC-H instructions and cycles (`target/tpch/ipt.sh`, `both.sh`): not worse.
3. A micro-benchmark with `strings.EqualFold` and `strings.TrimSpace` in loops, and a constructor `NewT()` followed by uses of its
   result: the call is merged or hoisted, and the nil check is gone in the IR.
4. ck2 (testdir, cargo tests, std ratchet, gc's run tests, GC stress).

## Risks

- **A wrong `Read`** on a function that writes would let callers keep stale values, which is a miscompilation. Two checks guard
  against it:
  - A debug check (`DYIGO_CHECK_ATTRS=1`): for each function given an attribute, its own optimised definition must have the same
    or a stronger memory attribute in LLVM. A mismatch is printed, so that the analysis can be compared with LLVM's own inference on
    all functions that have a body somewhere.
  - The ratchets.
- **Size of the change.** One analysis of about 300 lines, plus the emission of attributes; no change to TIR.

## Review

An agent reviewed this design and probed LLVM 18 with dyigo's pipeline. Its findings:

1. **`memory(none)` is wrong for any function that can panic.**
   - A panic runs deferred functions inside the panicking call, so such a function at least reads all memory (design/o2/02).
   - LLVM acts on it: `store 1, @g; call @f() memory(none); store r, @g` loses the first store, and a deferred closure of the caller
     would see the stale value.
   - Nil, bounds, division and conversion checks are explicit branches to calls of `rt_panic_*`; ImplicitNullChecks runs after
     register allocation. So almost no function would be `None`.
2. **Writes the list missed:**
   - variables of another function that a closure reaches (not `heap` when the closure does not escape);
   - `Storage::Caller` (variants such as `strings.ToLower$buf`);
   - every statement with a destination variable;
   - `Clear` of slices, `Extend`, map iteration, `Forward` and `DeferCallee`;
   - `Append` and `MakeSlice` on the stack, which can still grow on the heap.
3. **What LLVM 18 does with these attributes.**
   - EarlyCSE and GVN merge two `memory(read)` calls without `willreturn`.
   - LICM hoists such a call only from the loop header, before any instruction that is not `willreturn`, so hardly ever in Go
     loops.
   - Loads are still kept in registers across the call.
4. **`noalias` needs "escapes only through the result"**, which escape analysis does not leave behind.
5. **The proposed check against LLVM's own inference cannot work**, because LLVM infers `readwrite` for every function with a check,
   since `rt_panic_*` has no attributes.
6. **The gain from the TIR analysis looks small.** The frequent callees allocate, call through interfaces or write the caller's
   buffer.

   A cheaper step comes first: declare the calls of `rt_panic_*` and `gopanic` `memory(read) noreturn cold`, which is sound by the
   rule of design/o2/02. LLVM then infers `memory(read)`, `nonnull` and a correct `noalias` itself, for functions within a module and
   for imported copies. The remaining advantage of the TIR analysis is only that it needs no order between the compilations of
   modules.

## Plan after the review

**Step A (built).** The calls that only panic carry `memory(read) noreturn cold` at the call site: the checks of `Emit::check` and
`nil_check`, `rt_panic_assert`, `rt_panic_range_state` and `gopanic`.
- This is sound for the reason of design/o2/02. Writes by deferred functions are seen where execution resumes, at a checkpoint
  (`returns_twice`), never after the call.
- It lets LLVM's `FunctionAttrs` infer `memory(read)` or `argmem` for definitions and for imported copies whose only writes were
  these calls. Before, every function with a check counted as writing all memory.

**Step B (only if worth it).**
1. Run the TIR analysis in a counting mode first, with the corrections above:
   - `Read` at best for anything that can panic;
   - all writes to variables of other functions, and through every destination;
   - `Storage::Caller`;
   - no `noalias`.
2. Weigh the counts with the profile of goopg's `pgbench -S` and TPC-H.
3. Emit attributes on declarations only if calls that matter gain.

## Result

**Step A.**
- A function with a nil check and a bounds check that only reads (`func sum(t *T, i int) int { return t.a + t.s[i] }`) is now inferred
  `memory(read)`, and two calls of it with nothing written in between become one. Before, LLVM inferred nothing for it.
- At -O0 the calls get only `noreturn cold`: LLVM's FastISel drops calls that do not write memory and whose result is unused, so
  the panic was lost (found by tests/diff/panicread.go at -O0).
- tests/diff/panicread.go checks that stores in front of a call that panics are seen by deferred functions, with and without
  recover, at -O0 and -O2 and under GC stress.

goopg:

| Measure | Result |
|---|---|
| `pgbench -S`, instructions | 0.3 % fewer |
| `pgbench -S`, cycles | within the noise |
| TPC-H, geometric mean of times | 1.00 on a second run (1.02 on a first run with the machine loaded) |
| ck2 | passes |

**Step B is not built.** The review's count suggests that the frequent callees across modules would stay `Any`, and goopg shows no
gain from step A that step B would multiply. It can be taken up again if a profile shows calls of readers in other modules in hot
loops.
