# Hints and options of LLVM 18 that dyigo does not use yet

This survey looks for two kinds of help that dyigo could get from the LLVM it uses:
- **Information** that dyigo could pass to LLVM so that LLVM optimizes more: attributes, metadata and profile data.
- **Options** that switch optimizations on or off, or change their limits, and that dyigo does not set today.

For each candidate it gives what it would gain, what it would cost and what could go wrong in Go. It does not change the compiler.

## 1. Setting

### Version
- **libLLVM 18.1.3** (Ubuntu package `libllvm18 1:18.1.3-1ubuntu1`), loaded as a shared library by `crates/llvm` (see `build.rs`).
- Only the C API is used. There are no `opt` or `llc` tools on the machine.

### How dyigo drives LLVM
All of this is in `crates/llvm/src/lib.rs`.

| What | Value |
|---|---|
| Middle end | `LLVMRunPasses` with `default<O3>` followed by `function(place-safepoints)`, with default `LLVMPassBuilderOptions` |
| Target machine | `LLVMCreateTargetMachine(..., level, reloc 1 = static, code model 0)`. **`level` is 2 (Default) for optimized builds, not 3 (Aggressive).** |
| Processor | ZEN3 by default: `x86-64-v3` plus `aes`, `pclmul`, `vaes`, `vpclmulqdq`, `sha` and `adx`, with `"tune-cpu"="znver3"`. `-march` and GOAMD64 choose others. |
| Command-line options | `-spp-no-entry`, `-enable-implicit-null-checks`, `-inline-threshold=600`, plus anything in `DYIGO_LLVM_ARGS` |
| Function attributes | `"function-inline-threshold"="225"` on modules over `LARGE_MODULE` |
| After LLVM | dyigo's own late passes (`late.rs`, `keep.rs`) |

### What dyigo already tells LLVM

Counted in the emitter's sources and in the modules of a small program (`DYIGO_DUMP_MODULES`).

**Out-pointers for results** are already `noalias nocapture writeonly`.

**Definitions.** For example, `define internal swiftcc i64 @"main.sum"(ptr nest noalias readonly %ctx, ptr %p0, {ptr, i64, i64} %p1)`
with these attributes:
- `nounwind`, `"frame-pointer"="all"`, `"disable-tail-calls"="true"`;
- `"split-stack"` or `"gc-leaf-function"`, `"tune-cpu"`;
- `gc "statepoint-example"` and a section per function.

**Declarations** of functions in other modules carry only `nounwind`; O5.1 covers this gap. This includes the allocators:

```
declare hidden swiftcc ptr @"runtime.newobject"(ptr nest, ptr) nounwind
```

**Runtime calls** get `memory(...)` effects at the call site (design/o2/02). Calls that only panic also get `cold noreturn` (O5.1).

**Metadata.** In the modules of the small program:

| Metadata | Count |
|---|---|
| `!range` (bools, lengths and the like) | 3 800 |
| `!make.implicit` (nil checks done by faulting loads) | 1 223 |
| `!prof` branch weights | 351 |
| `!invariant.load` | 40 |

There is no `!tbaa`, no `!alias.scope`/`!noalias`, no `!nonnull` and no `!noundef`.

**Profiles.** With `-pgo`, a pprof profile is used in three places:
- the inliner's hints;
- `branch_weights` on `if`s (`cond_br_weighted`);
- the order of functions at link time.

No `function_entry_count` and no `ProfileSummary` reach LLVM.

### Method
- **Two tools were added for this survey.**
  - `DYIGO_PASS_LOG=1` makes `crates/llvm` turn on the pass builder's debug logging, which prints each pass as it runs.
  - The `compile` example prints the module after optimization when `PRINT` is set:
    `PRINT=1 target/release/examples/compile file.ll`.
- **The options of this LLVM** were listed with `DYIGO_LLVM_ARGS=--help-list-hidden`: 2 274 in all.
- **Each claim marked "probe"** comes from a small IR file compiled both with and without the hint or option. The probes are
  reproduced in the appendix.

**Passes that run in `default<O3>` here** (from `DYIGO_PASS_LOG` on a module with a loop):
- These run, among others: IPSCCP (with function specialization), CallSiteSplitting, ArgumentPromotion, the inliner, SROA, EarlyCSE,
  GVN, JumpThreading, CorrelatedValuePropagation, ConstraintElimination, ControlHeightReduction, SimpleLoopUnswitch, LICM,
  IndVarSimplify, LoopIdiom, LoopDeletion, LoopDistribute, LoopLoadElimination, the loop and SLP vectorizers, LoopUnroll, DSE,
  MemCpyOpt and TailCallElim.
- TailCallElim runs but does nothing, because every function has `"disable-tail-calls"`; a self-recursive tail call stays a call.
- These do not run: GVNHoist, GVNSink, LoopInterchange, LoopFlatten, LoopUnrollAndJam, LoopVersioningLICM, DFAJumpThreading,
  HotColdSplitting, MergeFunctions and the Attributor.

## 2. Information dyigo could pass

### A1. Attributes of allocation functions (recommended)

**What.** Mark the allocators that cannot panic:
- **Which functions.** `runtime.newobject` and the `mallocgc*SC*` variants. dyigo always passes `needzero=1` to the variants, and
  the tiny block is zeroed too.
- **Their declarations.** `noalias nonnull align 8` on the result, and `allockind("alloc,zeroed")`.
- **Their call sites.** Where the size is known from the type, `dereferenceable(N)` on the result (A4).
- **`"alloc-family"` is not needed.** The review's probes show that `allockind` alone is enough to remove an unused allocation and
  fold a load to 0. `noalias` is what lets a store through another pointer leave the new object alone.

**Never on `makeslice`, `makeslicecopy` or `growslice`.** `allockind` lets InstCombine delete any call whose result is unused, even
one with side effects, and these functions panic on bad sizes:
- dyigo calls `makeslice` only to panic in `extend_slice` (crates/emit/src/stmt.rs). With the hint, that branch is deleted and the
  check becomes `llvm.assume`.
- `_ = make([]T, n)` with a negative `n` would no longer panic.

`makeslice` could get `noalias` alone, or a separate entry point once dyigo has proven the bounds.

**Probe 1.** The same three functions were compiled with and without the hints. Without them none of the three folds; with them all
three do:

| Function | Without hints | With hints |
|---|---|---|
| A new object that is only stored to | The call and the store stay | Both removed |
| A load from a new object, after a store through another pointer | The load stays | Folded to `0` (`noalias` and zeroed) |
| `p == nil` on a new object | The compare stays | Folded to false |

**Where it pays.** Escape analysis already puts non-escaping objects on the stack, so dead heap allocations are rare. The main gains
are two:
- **Alias analysis.** `noalias` separates a new object from every other pointer until it escapes. Stores to other memory then no
  longer force reloads of its fields, which helps constructors and builders after inlining.
- **Nil checks.** Fewer of the implicit nil checks on new objects remain.

**Cost.** Declarations in `crates/emit/src/runtime.rs` and the call sites of the allocators: tens of lines.

**Risks.**
- **Removed allocations.** LLVM may delete an allocation whose result is unused, so memory profiles would count fewer
  allocations. The review found no std test that relies on an allocation staying (`testing/allocs_test.go` stores each allocation
  in a global), but ck2 and the std tests must confirm it.
- **The collector.** It reads objects concurrently but never writes the program's view of them. Write barriers write the
  collector's own structures, so `noalias` holds.

### A2. `noundef` on parameters, results and loads (recommended, after a check)

**What.** Go has no undefined values, so every parameter and result of a Go function could carry `noundef`, except the `nest`
context, which dyigo passes as `poison` when a function has none (`line` in `crates/emit/src/lib.rs`). Loads that carry `!range`
could also carry `!noundef`.

**Probe 2.** A loop that branches on an `i1` parameter, and the Go form of `x > 0 && y < 10`:

| | Without `noundef` | With `noundef` |
|---|---|---|
| Unswitching on the parameter | `freeze i1 %flag` is inserted before the branch | No `freeze` |
| `x > 0 && y < 10` | Stays `select i1 %gt, i1 %lt, i1 false` | Becomes `and i1 %gt, %lt` |

**What it unlocks.** LLVM 18 checks `isGuaranteedNotToBePoison` in many places: InstCombine's folds of selects, SimplifyCFG's
speculation, CorrelatedValuePropagation, loop unswitching, and the `!range`/`!nonnull` facts on loads (without `!noundef` a
violated range gives poison rather than UB, so fewer passes can rely on it). Each case is small but common.

**Cost.** Small in the emitter: the parameter and result lists in `Emit::func` and in the declarations.

**Risks.**
- **Poison would become undefined behaviour.** Any path where dyigo passes poison today (apart from `nest`) would turn into UB.
- **Today such a path is harmless.** The `nuw`/`nsw`/`inbounds` flags that dyigo emits appear only after checks (slicing,
  `append`, `make`). If such a flag were wrong, the poison would today stay in an unused value; with `noundef` it would be UB.
- **The check.** Before building, verify with `DYIGO_VERIFY` and the whole test suite, and audit the aggregates built with
  `insertvalue` from `poison` (results with several values, `lib.rs`). Every field of these is filled today.
- **Padding read as whole words.** This is the main thing to audit. The `[words x i64]` buffers and the packing of direct interfaces
  (crates/emit) may write a struct field by field and then read it as `i64` words. The padding bits are then undef, and passing such
  a word with `noundef` is UB. About 20 `alloca_ll` sites need checking for "read before fully written".
- **Racy reads.** Word reads that race with a write, which Go's memory model allows, give undef in LLVM. This is theoretical and true
  today already.

### A3. Profile data in LLVM's own form (with `-pgso=false`, when profiles are used)

**What.** With `-pgo`, also emit:
- `!prof !{!"function_entry_count", N}` on each function from the profile's samples;
- the module flag `ProfileSummary`.

**What it unlocks.** Without a summary, `ProfileSummaryInfo` answers "not hot, not cold" for every function and call. With one:
- **The inliner** uses `-hot-callsite-threshold` (3000) for hot calls and `-inline-cold-callsite-threshold` (45) for cold ones.
- **Code placement.** Machine function splitting (`-enable-split-machine-functions`) and ext-TSP block placement become possible.
  The `.text.hot.`/`.text.unlikely.` prefixes would not apply: every dyigo function has an explicit section (`.text.go.<hash>`), and
  dyigo already orders functions at link time from the profile.
- **ControlHeightReduction**, which runs already, acts only with profile data.
- **Loop unrolling and code size.** Their size heuristics distinguish hot and cold code.

**Cost.** The counts per function are already in `dyigo_pgo::Profile`. Sampled profiles give relative counts; LLVM's sample
profile loader faces the same issue and scales them. Medium effort.

**Limits.**
- **Size optimization of functions with no samples.** With a summary present, a function whose `function_entry_count` is 0 is
  optimized for size; this is on by default. In the review's probe, such a loop was vectorized with masked tail folding and not
  interleaved. A pprof profile gives no samples to most functions, so A3 needs `-pgso=false`, or counts only on functions that have
  samples.
- **The gain is medium, not large.** The inliner already gets the profile's hints. What remains is the threshold for hot call sites
  and ControlHeightReduction.
- It helps only builds with a `default.pgo`; goopg is measured without one today.
- Splitting functions puts code in another section under the same symbol, so the runtime's symbol table must still map those pcs to
  the function before it is enabled.

### A4. `dereferenceable` on pointers known to be valid
**What.** Mark pointers that are known to point to an object as `dereferenceable(N)`:
- results of `newobject` (A1);
- addresses of globals (LLVM knows these already);
- pointers that dyigo's nil-check analysis (O5.4) has already proven checked.

With this, LICM and SimplifyCFG may load them speculatively (hoisting a load out of a loop or out of a branch).

**Not on parameters in general.** In Go a nil parameter must panic at the first dereference. With `dereferenceable` it would be
undefined behaviour instead, and LLVM may move the load anywhere. A call-site return attribute or `!dereferenceable` metadata on a
load is safe only where non-nil is proven.

**Gain.** Moderate, in loops that read fields of a struct under a condition.

### A5. Attributes of functions in other modules
**What.** Cross-module declarations carry only `nounwind`. This is O5.1's subject (design/o5/01-function-attributes.md); it is
listed here for completeness.

### A6. Metadata on loads of runtime data
**What.** Loads of itab pointers, type descriptors and method pointers could carry `!nonnull` (after the interface's nil check),
`!dereferenceable` and `!noundef`, besides `!invariant.load`, which 40 of them have now.

**Gain.** Small: mostly redundant checks and loads in code that calls interfaces.

### A7. Type-based alias analysis: not recommended
**What.** `!tbaa` would tell LLVM that an `int64` store cannot change a `*T` field. Go does not forbid type punning through
`unsafe.Pointer`, and `unsafe`, `reflect`, `encoding/binary` and the runtime rely on it, so a TBAA tree would be unsound in exactly
the code that is hard to audit. gc does not do type-based alias analysis either.

A narrow use (for example, keeping slice headers apart from slice data) would need its own audit of `unsafe.Slice`, `unsafe.String`
and `reflect.SliceHeader`, and is left out.

### A8. Hints that do not fit Go
- **`mustprogress` and `llvm.loop.mustprogress`.** Go allows infinite loops without side effects (`for {}`), so these would be
  wrong. Loops with a computable trip count do not need them anyway.
- **`willreturn` on declarations.** Calls that panic must happen; see O5.1.
- **`nofree` and `nosync` on Go functions.** Go code synchronises through channels and the scheduler. LLVM's inference of these on
  definitions is enough.

## 3. Options that dyigo does not set

### B1. Code generation at level 3 (Aggressive): one threshold (recommended to measure)

**What.** `LLVMCreateTargetMachine` receives level 2 for optimized builds; clang's `-O3` uses 3.

**Effect.** On real dyigo modules (`main`, `time`, `reflect` and the runtime's memory module) the review found a single difference:
- **What differs.** The threshold for tail duplication in block placement: 4 at Aggressive instead of 2. The assembly differs by 2
  to 4 % of lines.
- **How it was shown.** Level 3 with `-tail-dup-placement-aggressive-threshold=2` gives the same output as level 2, and level 2
  with `-tail-dup-placement-threshold=4` gives the same output as level 3.

**Cost.** None to try: `DYIGO_LLVM_ARGS=-tail-dup-placement-threshold=4`. It needs a measurement with goopg (`ipt.sh`, TPC-H) and
bent, watching code size, before it is adopted.

### B2. Function specialization for literal constants (relevant to O5.11)

**What.** IPSCCP's function specialization is enabled at O3, but with its defaults it did not clone a function that branches on a
literal argument (probe 3).
- **What clones it.** `-funcspec-for-literal-constant` together with lowered thresholds (`-funcspec-min-latency-savings=0`,
  `-funcspec-min-codesize-savings=0`, `-funcspec-min-inlining-bonus=0`) produces `fmt.specialized.1` and `fmt.specialized.2` for
  the calls with 16 and 10, and leaves the call with a variable alone.
- **`-force-specialization`** alone does not.

**Limit.** It works only on `internal` functions of the same module, about a fifth of dyigo's functions. Most calls cross modules,
which is why O5.11 plans the clones in TIR. A cheap first step would be to enable the option and measure how much of O5.11's gain it
already brings within modules.

### B3. Passes outside the default pipeline

| Option | What it does | For dyigo |
|---|---|---|
| `-enable-dfa-jump-thread` | Threads jumps through a `switch` in a loop whose next state is known (state machines) | Lexers, parsers and decoders written as `for { switch state {...} }`, such as goopg's SQL lexer. Measure. |
| `-enable-loop-versioning-licm` | Versions a loop on run-time alias checks so that loads can be hoisted | Go code aliases little, but LLVM cannot prove it; some loops over slices of structs. Measure. |
| `-enable-gvn-hoist`, `-enable-gvn-sink` | Hoists or sinks equal code from both sides of a branch | Mostly smaller code; little speed. Low priority. |
| `-enable-loopinterchange`, `-enable-unroll-and-jam`, `-enable-loop-flatten` | Nested-loop transformations | Numeric kernels only (some bent benchmarks); off by default in clang too. Low priority. |
| `-enable-loop-distribute` | Splits loops to vectorize part of them | The pass runs, but by default only for loops that ask for it in metadata. Low priority. |
| `-hot-cold-split` | Outlines cold blocks (dyigo's panic paths are `cold`) into new functions | **Not usable as is.** The outlined functions would appear in tracebacks and need split-stack checks, symbol-table entries and frames that `recover` understands. |
| `-enable-merge-functions` (or `LLVMPassBuilderOptionsSetMergeFunctions`) | Merges identical functions within a module | Merged functions change the names in tracebacks, and with `"disable-tail-calls"` its thunks become real calls with frames. Not recommended. |
| `-enable-machine-outliner` (`LLVMSetTargetMachineMachineOutliner`) | Outlines repeated instruction sequences | Smaller code, slower; the outlined pieces have no frame for tracebacks. Not recommended. |
| `-enable-ipra` | Uses each callee's real register use at calls within a module | Only for calls inside a module; to be tested with statepoints and split-stack. Low priority. |
| `-enable-ext-tsp-block-placement` | I-cache-aware block placement | Mainly useful with profiles (A3). |

### B4. Pass builder settings in the C API
LLVM 18's C API offers 12 setters on `LLVMPassBuilderOptions`: LoopInterleaving, LoopVectorization, SLPVectorization, LoopUnrolling,
ForgetAllSCEVInLoopUnroll, LicmMssaOptCap, LicmMssaNoAccForPromotionCap, CallGraphProfile, MergeFunctions, InlinerThreshold,
VerifyEach and DebugLogging.

dyigo leaves them all at their defaults. Vectorization (loop and SLP) and unrolling run, as the pass log shows. Only MergeFunctions
(B3) and InlinerThreshold matter: dyigo sets the latter through `-inline-threshold`, which has the same effect.

There is also `LLVMCreateTargetMachineWithOptions`, which would set the code generation level of B1 explicitly.

### B5. Options checked and of little or no value
- **`no-trapping-math` and `vscale`.** No effect on x86 without constrained floating point or SVE.
- **`prefer-256-bit`.** Matters only with GOAMD64=v4.
- **Conditional stores and interleaved accesses** in vectorization. Already on for x86.
- **ISA features missing from ZEN3.** Irrelevant to code generation; `tune-cpu=znver3` already supplies the tuning.
- **`-align-loops`.** Small; measure only.

### B6. Options already in use
These are set already and nothing about them changes:
- `-inline-threshold=600`, and `"function-inline-threshold"="225"` on large modules;
- `-enable-implicit-null-checks`, `-spp-no-entry`;
- the processor and its tuning.

## 4. What dyigo's design rules out
- **Traceback and stack-check attributes.** `"frame-pointer"="all"`, `"disable-tail-calls"="true"` and `"split-stack"` are required
  by tracebacks, `recover` and the goroutine stacks. Options that would remove them (no frame pointer, tail calls) are not
  candidates.
- **New functions LLVM invents.** Hot/cold splitting, the machine outliner and merged functions create or remove functions that the
  runtime's symbol table, the stack checks and `runtime.Callers` must know. Each would need its own support in `crates/rt`.
- **Tail calls.** `"disable-tail-calls"` also rules out tail-recursion elimination.
- **Explicit sections.** Each function's own section keeps LLVM from placing functions in hot and cold sections; dyigo orders them
  at link time instead.
- **GC model.** `gc "statepoint-example"` and `place-safepoints` stay. Nothing above depends on a different GC model.

## 5. Recommendations, in order

| # | Item | Expected gain | Cost | Next step |
|---|---|---|---|---|
| 1 | A1 for `newobject` and `mallocgc*SC*` (`noalias nonnull align 8`, `allockind("alloc,zeroed")`), with `dereferenceable(N)` at their call sites (A4); not `makeslice` | Alias analysis and nil checks around new objects | Small | Build, run ck2 and the std tests, measure goopg |
| 2 | B1: `-tail-dup-placement-threshold=4` | Small; block placement | None | Measure goopg and bent, with code size |
| 3 | A2: `noundef` | Many small folds | Small, after the audit of padding read as words | Build behind a switch, run all tests, measure |
| 4 | B2: specialization of literal constants | Part of O5.11 within modules | Options only | Measure before building O5.11 |
| 5 | B3: DFA jump threading, LoopVersioningLICM | Specific loops (state machines, slices) | Options only | Measure goopg and bent |
| 6 | A3 with `-pgso=false`, counts only on sampled functions | Medium, for builds with profiles | Medium | After the first five; needs a goopg profile |
| 7 | A6 and the rest of A4 | Small to moderate | Medium | Later |

## Review

An agent reviewed this survey with its own probes, compiling real modules at both levels. Its corrections are applied above:
- **`allockind` on `makeslice` would delete panics.** A1 is limited to allocators that cannot panic.
- **`"alloc-family"` is not needed.** `allockind` alone is enough.
- **B1 reduces to one threshold**, so it can be tried with an option.
- **A3's risk and gain.** Profile-guided size optimization of functions without samples (`-pgso`) is a risk; the section prefixes do
  not apply, and the gain is medium.
- **A2's audit** now includes padding read as whole words.
- **Smaller points:** TailCallElim does nothing under `"disable-tail-calls"`; result out-pointers are already `noalias`;
  MergeFunctions is ruled out; the options of little value are listed in B5.

## Appendix: probes

The probes were run with `PRINT=1 target/release/examples/compile probe.ll`, which uses the default target (ZEN3) and dyigo's
pipeline and options. Extra options were given through `DYIGO_LLVM_ARGS`.

**Probe 1 (A1).** Declaration:

```
declare swiftcc noalias nonnull dereferenceable(16) ptr @newobject(ptr nest, ptr) nounwind allockind("alloc,zeroed") "alloc-family"="go"
```

(Probe 1 used `makeslice`-free code; see A1 for why `makeslice` must not get `allockind`.)
- `unused`: allocates and stores 1. With the hints it becomes `ret i64 0`; without them the call and the store remain.
- `fwd`: allocates, stores 7 through another pointer, loads the new object, then passes it to `@g`. With the hints the load folds
  to 0; without them it stays.
- `nil`: compares the new object with null. With the hints the compare folds to false; without them it stays.

**Probe 2 (A2).** A loop `s += a[i]` or `s -= a[i]`, chosen by an `i1 %flag` parameter, followed by `select (x > 0) && (y < 10)`.
- Without `noundef`, unswitching inserts `freeze i1 %flag`, and the `select i1 %gt, i1 %lt, i1 false` stays.
- With `noundef` on the parameters, there is no `freeze`, and `and i1 %gt, %lt` replaces the select.

**Probe 3 (B2).** An internal `@fmt(x, base)`: if `base == 10` it runs 30 divisions by constants, otherwise 30 divisions by
`base`. It is called with 10 (twice), with 16, and with a variable.
- With the defaults, `-funcspec-for-literal-constant` alone, or `-force-specialization`: no clone.
- With `-funcspec-for-literal-constant` and the minimum savings set to 0: two clones, and the call with a variable keeps the
  original.
