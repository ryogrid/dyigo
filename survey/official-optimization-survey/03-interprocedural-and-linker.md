# Survey: gc's interprocedural and whole-function optimisations and the linker, compared with dyigo

The gc source is `reference/go/src/cmd/compile/internal` (go1.27.4). The dyigo source is `crates/*` at HEAD (08461da plus the
uncommitted recursive-inlining work). Every claim was checked against the code. Items marked **[exp]** were also checked by compiling
test programs with `target/release/dyigo emit-llvm` or `dyigo escape`/`inline`, and with the system `go` 1.26.8 using `-gcflags=-m`.
Those programs were not kept; labels such as t4 or t7 name them.

Note: `dyigo escape` runs **without** TIR inlining (`crates/driver/src/main.rs:front_end`, `!o.log_escape`), so its decisions
compare with `gc -m -l`, not with what the compiler really does. To see the real result, use `emit-llvm`.

Abbreviations: Has = dyigo has it or an equivalent. Part = partial. No = missing. "Ver." = the Go version that added the gc
feature, where it is recent.

## Main finding (new, verified)

**Range-over-func over iterator constructors such as `slices.Values`, `maps.Keys` and user functions that return closures heap-allocates,
whenever the program has at most two loop bodies of the same yield type.** [exp t4, t7]

- `for v := range slices.Values(s) { t += v }` in a function that is not inlined. In gc 1.26 everything is inlined and nothing is
  allocated: it reports "inlining call to slices.Values… / …func1 / sum-range1". In dyigo, `main.sumA` makes **4 heap allocations per loop**:
  `t` (8 B), the seq closure (32 B), `.state` (8 B) and the body closure (24 B). `slices.Values` was inlined by LLVM (label
  `slices.Values[[]int,int].exit`), not by TIR.
- Cause: `devirt::value` (`crates/inline/src/devirt.rs`) runs before inlining. Because the yield type `func(int) bool` has ≤2 targets
  program-wide, it rewrites the `yield(v)` call inside `slices.Values[…].func1` into `if code == main.sumA-range1 {…}`. The IR of
  `slices.Values[[]int,int].func1` contains `icmp eq ptr %t32, @main.sum-range1`. The body closure captures variables, so it has an
  edge to its outer function (`crates/tir/src/scc.rs:callees`). That gives the cycle sumA → Values → Values.func1 → sumA-range1 → sumA.
  The cycle puts the iterator into the caller's SCC. `inline()` in `crates/inline/src/lib.rs` only gives a cost to components with a single
  root that no other member refers to, so `slices.Values` becomes non-inlinable. The escape analysis then sees an unknown func value,
  and the body closure, `t` and `s` escape.
- With three such loops (t7), devirt leaves the call alone (`targets.len() > 2`). `slices.Values` is then TIR-inlined and everything is on
  the stack (allocas only). The body is **still called indirectly** once per element (`call swiftcc i8 %t31.i16(...)`), because TIR never
  inlines func-value calls (next item). gc inlines the body.
- Fix options, both cheap. (a) Do not devirtualise func-value calls whose targets are closures with captures, or whose caller is a
  closure, before inlining; or make `scc::callees` ignore the `Func(f)` operand of a `CodePtr` comparison. (b) Run func-value
  devirtualisation after TIR inlining. **Benefit: high** for code that uses iterators (Go 1.23+ standard library: `slices.All/Values/Backward`,
  `maps.Keys/All`, `strings.SplitSeq/Lines` in 1.24, and so on). Cost: low.

## Table

| # | gc optimisation (file:function) | What it does | dyigo | LLVM? | Feasibility / benefit |
|---|---|---|---|---|---|
| 1 | Inlining budget: `inline/inl.go` `inlineMaxBudget=80`, `inlineExtraCallCost=57`, panic 1, throw 80, `CanInline`/`hairyVisitor` | Bottom-up cost model on the AST | **Has**, budget 200 (`MAX_COST`), same node costs (`crates/inline/src/lib.rs:Cost`), throw 80, `NoEscape`/`EscapeNonString`/byteorder are cheap | LLVM inlines the rest (threshold 600) | Done |
| 2 | Big functions: `inlineBigFunctionNodes=5000`, `inlineBigFunctionMaxCost=20` (`IsBigFunc`, `inlineCostOK`) | Limits inlining into huge functions | **Has** (`BIG`, `MAX_COST_IN_BIG`). Goes further: `MAX_COPIES`/`is_bulky` limit copies of bulky callees | – | Done |
| 3 | Closures inside inlinable functions: `hairyVisitor` `OCLOSURE` cost 15 | Functions that contain func literals can be inlined | **Has**: cost 16, closures are copied with the caller (`Inliner::closure`) | – | Done |
| 4 | **Inlining of closure / func-value calls**: `inl.go:inlCallee`/`InlineCallTarget` via `ir.StaticValue` (ReassignOracle); closures get 2× budget, a closure called once gets `inlineClosureCalledOnceCost=800` (`inlineCostOK`, `interleaved.go:edit` with `count==1`) | Inlines `f := func(){…}; f()`, a closure returned by an inlined call, the yield of range-over-func, and the range body into the iterator | **No.** `Inliner::stmts` only inlines `Callee::Static`. Escape turns single-target func values into `Callee::Known` (`crates/escape/src/lib.rs:decide`), and LLVM may then inline them, but only after escape analysis. [exp t6/t7: the range body stays an indirect call] | Partly: LLVM inlines Known calls. It often cannot forward a code pointer that went through the closure object. Allocations in the closure body that flow to the caller stay on the heap | Medium cost (reuse `Analysis::assigned`/`held` logic in the inliner, copy the closure body as `expand` does). **High** benefit for range-over-func and functional code |
| 5 | Interleaved devirtualise + inline (`inline/interleaved/interleaved.go:DevirtualizeAndInlinePackage`, `fixpoint`), ver. 1.22 | After each inlining, static devirtualisation can expose new inlines | **Has**: up to 4 rounds of `stmts` + `devirtualize` per function (`Inliner::function`) | – | Done |
| 6 | Recursive functions: `canInlineCallExpr` refuses only the immediately repeated cycle (`InlTree` parents); since 1.25 one level of self-inlining | Inlines a recursive function once | **Has** (uncommitted): `recursive` in `inline()`, design/o2/10 | – | Done |
| 7 | Functions with loops (since 1.16), `for range`, `switch`, labelled `break`/`goto` | Inlinable | **Has**, except runtime functions with loops in non-runtime callers (`keeps`, for preemption) | – | Done |
| 8 | `select` in inlinable functions: `hairyVisitor` has no case for `OSELECT`, so it is allowed | Functions with `select` can be inlined | **No**: `Stmt::Select` sets `possible=false` (`Cost::stmt`) | LLVM inlines them later, but channel ops don't care about escape much | Low cost (lowering of select already uses labels/blocks that `copy` renames). Low–medium benefit (small select helpers such as `trySend`/`ctx.Done` checks) |
| 9 | `defer`, `go`, `recover`, `OTAILCALL`, `deferrangefunc`: never inlined (`hairyVisitor`) | – | **Same**: `Go/Defer/DeferCallee/Recover` give `possible=false`. gc's own TODO "maybe we could allow inlining of recover() now" is unchanged | – | Parity |
| 10 | GetCallerPC/SP, `go:noinline`, `go:norace`, `uintptrkeepalive`, `uintptrescapes`, `yeswritebarrierrec` (`InlineImpossible`) | Directives that forbid inlining | **Has** the relevant ones (`Inliner::inlinable`: noinline, nosplit+loop, c_frame, uintptr_escapes, wrapper, `GetCallerPC/SP`, `runtime.GC`, entersyscall) | – | Parity |
| 11 | PGO hot-callsite inlining: `inlineHotMaxBudget=2000`, `inlineCDFHotCallSiteThresholdPercent=99` (`PGOInlinePrologue`, `hotNodesFromCDF`, `inlineCostOK`); hot callers that are big are refused | Larger budget at hot edges | **Has**: `MAX_COST_HOT=2000`, `Profile::hot` = 99 % CDF (`crates/pgo/src/lib.rs`), `Inliner::is_hot` | – | Done. Open: build cost of goopg with a profile (691 s) |
| 12 | PGO hot *function* budget: `inlineBudget` uses `IsPgoHotFunc` to give hot functions 2000 | – | **No** (only per call edge) | – | Low cost; small benefit once the call-edge rule exists |
| 13 | New inliner heuristics `inlheur` (`scoring.go`: passConstToIf −20, passFuncToIndCall −25, panicPath +40, inLoop −5, …) | Score adjustments per call site | **N/A**: only with `GOEXPERIMENT=newinliner`, off by default (`inlheur.Enabled`, `internal/buildcfg/exp.go` baseline). dyigo has a similar rule: `PARAM_CALL=17` for calls of a parameter | – | Not needed for parity. "Tried without gain" in TODO covers loop-based budgets |
| 14 | SIMD credit `simdCreditMultiplier` ×3/×16 (ver. 1.26, GOEXPERIMENT simd) | Inlines functions with SIMD types | **N/A** (no `simd/archsimd` support seen) | – | Only if the simd package is supported |
| 15 | Static devirtualisation: `devirtualize/devirtualize.go:StaticCall`, `concreteType1` (since 1.25 it follows several assignments of the same type, type asserts, and results of inlined calls via `State.InlinedCall`) | Interface call → direct call when the concrete type is known locally | **Has, and goes further**: whole-program class-hierarchy analysis with ≤3 targets and a nil check (`devirt.rs:method`), plus local single-assignment (`Inliner::devirtualize`). The local part ignores multiple same-type assignments and type asserts | – | The whole-program pass covers most cases. Low benefit |
| 16 | PGO devirtualisation of interface **and func-value** calls (`devirtualize/pgo.go:ProfileGuided`, `findHotConcreteCallee`; func values since 1.22). Only if the callee could be inlined | Guarded direct call to the hottest callee | **Has**: `devirt.rs:hot` for methods and values (`If TypeIs`/code-pointer compare). Does not require inlinability | – | Done |
| 17 | Generic calls through dictionaries (GC-shape stencilling) | gc cannot devirtualise method calls on type params | **Goes further**: dyigo monomorphises (`slices.Index[[]int,int]` etc.) | – | – |
| 18 | Escape: leak kinds heap / **mutate** / **callee** (`escape/leaks.go`, `paramTag`; ver. 1.22) | A parameter that is only called or mutated does not make the argument escape | **Has**: `ESCAPES`, `MUTATES`, `CALLS`, `RETURNED` (`crates/escape/src/graph.rs`) | – | Done |
| 19 | `ir.ReassignOracle`/`StaticValue` in escape (`escape.go:reassignOracle`, `rewriteWithLiterals`, ver. 1.24–1.25): make caps that are constants, `len(slicelit)`, and constants in `OCONVIFACE` | Gives `make` a constant size (stack); constant interface data goes to static data | **Has**: `Analysis::assigned/held/constants`, `constant(cap)` in `decide`, constants in `ToIface`. **Missing**: the `len(slicelit)` case | – | Low / low |
| 20 | Variable-size `make([]T, n)` on the stack up to `VariableMakeThreshold=32` B (`walk/builtin.go:walkMakeSlice`, ver. 1.25) | Run-time check `cap <= K`, then a stack array | **Has, larger**: 128 B (`MAX_VARIABLE`, `crates/emit/src/stmt.rs:make_slice`) | – | Done |
| 21 | First append backing store on the stack (`ssagen/ssa.go:append`, `getBackingStoreInfoForAppend`, 32 B, ver. 1.25) | A non-escaping `append` from empty uses a stack buffer | **Has**: `MAX_FIRST=32`, once per slice variable (`stmt.rs:append`) | – | Done |
| 22 | **move2heap** (`slice/slice.go`, `ssa.go:move2heap`, `growsliceBuf`, `moveSlice*`, ver. 1.26) | A slice built by appends and then returned/escaping keeps its intermediate backing stores on the stack, and is copied to the heap once at the exclusive→non-exclusive transition | **No** (design/03 lists it as "not ported"). dyigo's `variant.rs` (memory of the caller) only covers objects of constant size | – (runtime allocation semantics) | High cost (exclusivity analysis ~500 lines in gc + runtime `moveSlice`/`growsliceBuf`). Medium benefit: "growth of slices and maps 10 %" of goopg heap objects (TODO) |
| 23 | Alias analysis for appends + `growsliceNoAlias`/`freegc` (`escape/alias.go`, ver. 1.26) | Frees the old backing store on growth | **N/A by default**: only with `GOEXPERIMENT=runtimefreegc` (off) | – | Not needed |
| 24 | string ↔ []byte temporaries: `walk/order.go` `OBYTES2STRTMP` (map keys, comparisons, concat), `OSTR2BYTESTMP`; zero-copy `[]byte(s)` when not mutated (`escape.go`, `Debug.ZeroCopy`); 32-B `tmpstringbufsize` stack buffers | Avoids copies and allocations | **Has**: `share` (string(b) used inside an operation), `Storage::Shared` for `[]byte(s)` not mutated, 32-B buffers (`emit/src/expr.rs`). **Missing** (design/03): `string(b)` held in a variable whose only use is a map lookup | – | Low |
| 25 | Closure and method-value allocation: by-value capture ≤128 B and not reassigned (`escape.go:flowClosure`); stack closures; static funcsyms for closures without captures | – | **Has**: `Var::by_ref` decided by the lowering; closures are `Storage` sites | – | Parity |
| 26 | Defer records: open-coded defers / stack defers (`ssagen`, `escape` `ODEFER` loop depth) | Avoid heap defer records and checkpoints | **Has, own design** (design/o2/01, 05; `crates/emit/src/defers.rs`) | – | Done |
| 27 | Per-iteration loop variables (`loopvar/loopvar.go:ForCapture`, ver. 1.22): rewrites only captured or address-taken variables; escape decides on the heap | – | **Has**: per-iteration declaration with a hidden carrier location (design/03 "Inlining and escape analysis"; `Analysis::looping`, `Pointer::…` last-iteration value) | – | Parity |
| 28 | Range-over-func rewrite (`rangefunc/rewrite.go`) | Body → closure + `#state`/`#next` checks | **Has** (`crates/lower/src/rangefunc.rs`), same state constants. Performance depends on items 4 and the main finding | – | See above |
| 29 | `deadlocals` (`deadlocals/deadlocals.go`, ver. 1.24) | Removes assignments to unused locals before escape analysis | **Not needed**: in dyigo's graph a store to an unused local flows only to that local, and LLVM removes dead stores | yes | – |
| 30 | Escape summaries for interface calls: gc lets arguments of interface calls escape | – | **Goes further**: union of all target summaries (`Analysis::method`, `order`) | – | – |
| 31 | Results allocated by the callee: gc only avoids the heap when it inlines | – | **Goes further**: `f$buf` variants in caller memory (`crates/escape/src/variant.rs`), stores through pointers (`pointees`, `Leaks::content`) | – | – |
| 32 | Static init of globals: `staticinit/sched.go:StaticAssign`, `staticcopy` (`var a = b` where b is static), `addStr`, closures | Global initialisers become data | **Part**: literals, `&global`, funcs, `ToIface` of statics (`crates/lower/src/stat.rs:is_static`). No `staticcopy` of other static globals, no constant string concat other than by the type checker | Partly (LLVM GlobalOpt can fold stores of constants in `init`, but not heap objects) | Low cost. Low benefit at run time, but more globals become read-only (design/o2/03) |
| 33 | **Inlined calls in static init**: `staticAssignInlinedCall` (e.g. `var ErrX = errors.New("x")` → static `&errorString{"x"}`) | Turns sentinel errors and similar into static data | **No**: `static_data` runs at lowering, before inlining. These globals are built in `init`, on the heap, and are not read-only (design/o2/03 notes they are the most-read globals) | No (`runtime.newobject` is opaque) | Medium cost (needs a post-inline static evaluator on TIR). Medium benefit: hundreds of `errors.New` globals (about 113 in goopg, 530 in the standard library), `err == ErrX` loads, and init time |
| 34 | Outlined map initialisers (`staticinit/sched.go:tryWrapGlobalInit`/`OutlineMapInits`, `AddKeepRelocations`) + linker deadcode | Unused global maps are never built | **No**: every `init` runs all map initialisers; `find_unused` only prunes functions | No | Low cost (skip assignments to globals that nothing reads after `find_unused`). Low–medium: startup time and binary size (unicode tables, etc.) |
| 35 | Linker deadcode of functions (`cmd/link/internal/ld/deadcode.go`) | Reachability from entry points | **Has**: `find_unused` in `crates/inline/src/lib.rs` + `lld --gc-sections` (`crates/driver/src/main.rs`) | – | Done |
| 36 | Method pruning: keep methods only if a *reachable* interface call uses that name+signature (`R_USEIFACEMETHOD`), all exported ones if `reflectSeen` (`IsReflectMethod`), plus **`R_USENAMEDMETHOD`** for `MethodByName("const")` (ver. 1.22) | Smaller binaries; fewer method tables | **Part**: `Lower::live_methods` (`crates/lower/src/types.rs`) keeps methods matching *any* interface type in the program, and all exported ones if the `reflect.*Method*` symbols merely exist. No named-method case | – | Low cost. Benefit: binary size and compile time (fewer methods compiled), not speed |
| 37 | Itab pruning (`deadcode.go` with `R_USEIFACE`, unused itab entries) | – | dyigo makes method tables only for types that `live_type` reaches (converted to an interface) | – | Not verified in detail; low priority |
| 38 | Function alignment: `cmd/link/internal/amd64/l.go funcAlign=32`, `-funcalign` | 32-B aligned functions | Uses LLVM's x86-64 default (16 B preferred function alignment; loop alignment by LLVM); no explicit setting in `crates/llvm` | yes | Trivial to try (`-align-all-functions=5` in `DYIGO_LLVM_ARGS`). Usually noise |
| 39 | PGO hot-loop alignment (`ssagen/ssa.go`, `HotPgoInitial`, 64 B if ≤31 B remain; `ssa/looprotate.go`) | Aligns hot loop headers | **No** (no hotness passed to LLVM; TODO "Profiles: counts of functions and a summary for LLVM" is open) | Would, if given `!prof`/function entry counts (`hot`/`cold`, `.text.hot`, `MachineBlockPlacement`) | Medium cost (emit `function_entry_count` and branch weights from pprof). Medium benefit; also lets LLVM optimise cold code for size |
| 40 | Function layout by profile | gc has none (linker lays out by package order) | dyigo has none either; sections are `.text.go.<hash>` | lld `--symbol-ordering-file` could | Low priority |

## Short notes

- **dyigo goes further** in: escape summaries for interface calls (30), caller memory for results (`variant.rs`) and stores through
  pointers (31), whole-program class-hierarchy devirtualisation with up to 3 targets and func values with up to 2 (15), monomorphisation (17),
  128-B variable `make` (20), and read-only globals (design/o2/03).
- **Recent gc work (1.22–1.27) that dyigo lacks**: closure-call inlining with ReassignOracle and the called-once budget (4; 1.22 interleaved);
  `move2heap`/`growsliceBuf` (22; 1.26); `R_USENAMEDMETHOD` (36; 1.22); `len(slicelit)` in `rewriteWithLiterals` (19; 1.25); PGO
  hot-block alignment (39; 1.23). The 1.26 `alias.go`/`freegc` and `newinliner` are experiments that are off by default. `deadlocals` (1.24) is not
  needed.
- **Older gc features that dyigo lacks**: `select` in inlinable functions (8); inlined calls in static init (33); outlined map inits (34);
  `staticcopy` (32).
- **Priority by benefit/cost**: (1) the devirt/SCC interaction that disables iterator inlining (main finding): cheap, high. (2) TIR
  inlining of known closure / func-value calls (4): medium cost, high (range-over-func bodies, closure-returning helpers). (3) Static init after
  inlining (33). (4) `move2heap` (22). (5) Profile counts to LLVM (39). The others are low.
- Range-over-func with a static iterator function (`for v := range seq`, t6) is already fine for allocation (the closure is on the stack).
  The body is still an indirect call guarded by the devirtualised code-pointer comparisons, which LLVM does not fold.
