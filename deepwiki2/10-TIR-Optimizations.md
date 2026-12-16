# TIR Optimizations

<details>
<summary>Relevant source files</summary>

- [`crates/inline/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/inline/Cargo.toml)
- [`crates/inline/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/inline/src/lib.rs)
- [`crates/inline/src/devirt.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/inline/src/devirt.rs)
- [`crates/inline/src/bounds.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/inline/src/bounds.rs)
- [`crates/escape/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/escape/Cargo.toml)
- [`crates/escape/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/escape/src/lib.rs)
- [`crates/escape/src/variant.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/escape/src/variant.rs)
- [`crates/escape/src/graph.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/escape/src/graph.rs)
- [`crates/pgo/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/pgo/Cargo.toml)
- [`crates/pgo/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/pgo/src/lib.rs)
- [`crates/tir/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/tir/src/lib.rs)
- [`crates/tir/src/scc.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/tir/src/scc.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/main.rs)
- [`crates/emit/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/emit/src/lib.rs)

</details>

The TIR optimizations are the whole-program passes that run on the `dyigo_tir::Program` produced by [Lowering to TIR](9-Lowering-to-TIR.md) and before [Code Generation (emit)](11-Code-Generation-emit.md). They live in three workspace crates: `dyigo-inline` (inlining, devirtualization and bounds-check-free loop splitting), `dyigo-escape` (escape analysis plus caller-allocated result variants) and `dyigo-pgo` (a reader for pprof CPU profiles, `default.pgo`). Each pass mutates the `Program` in place: function bodies are rewritten, `Func::unused` is set on functions nothing refers to any more, `Var::heap` and every `Storage` of an allocation are decided, and new variant functions are appended. Every crate names its Go oracle in its module doc comment (`cmd/compile/internal/inline/inl.go`, `devirtualize/devirtualize.go`, `cmd/compile/internal/escape`, `cmd/internal/pgo/pprof.go`), and the goal is to make the same decisions as gc.

Control enters from `crates/driver/src/main.rs:front_end`, which calls the passes in a fixed order after `dyigo_lower::lower` and hands the optimized program (and the optional profile) to `dyigo_emit::emit`. LLVM then does the remaining optimization (see [LLVM Backend](12-LLVM-Backend.md)); the module doc of `crates/inline/src/lib.rs` states that only small functions are inlined here so that escape analysis can see through them, and "LLVM inlines the rest".

## Components

- [10.1 Inlining](10-TIR-Optimizations/10.1-Inlining.md) — `crates/inline/src/lib.rs:inline` copies the bodies of cheap functions (cost budget `MAX_COST = 200`, `MAX_COST_HOT = 2000` for hot calls) into callers, component by component, then marks unreachable functions with `find_unused`.
- [10.2 Devirtualization](10-TIR-Optimizations/10.2-Devirtualization.md) — `crates/inline/src/devirt.rs:direct_calls` replaces interface-method calls and func-value calls that can reach at most `MAX = 3` known targets with direct calls, using the closed world of method tables (unless `reflect.StructOf` is used outside package `reflect`).
- [10.3 Bounds-Check-Free Loop Splitting](10-TIR-Optimizations/10.3-Bounds-Check-Free-Loop-Splitting.md) — `crates/inline/src/bounds.rs:split_loops` duplicates counted loops behind a guard such as `a >= 0 && n <= len(s)` so that the guarded copy needs no index checks; skipped for runtime packages.
- [10.4 Escape Analysis](10-TIR-Optimizations/10.4-Escape-Analysis.md) — `crates/escape/src/lib.rs:analyze` builds a location graph (`crates/escape/src/graph.rs`) per batch of mutually recursive functions, bottom-up, and decides stack versus heap for variables and allocations.
- [10.5 Caller-Allocated Result Variants](10-TIR-Optimizations/10.5-Caller-Allocated-Result-Variants.md) — `crates/escape/src/variant.rs` creates variants of functions that return fresh objects, taking memory of the caller as an extra first parameter (`Storage::Caller`), and drops unused variants with `drop_unused`.
- [10.6 Profile-Guided Optimization](10-TIR-Optimizations/10.6-Profile-Guided-Optimization.md) — `crates/pgo/src/lib.rs:Profile::read` parses a (gzip-compressed, `crates/pgo/src/inflate.rs`) pprof protobuf into per-line call weights consumed by inlining, devirtualization and emit.

## Subsystem diagram

```mermaid
flowchart TD
    LOWER["dyigo_lower::lower (crates/lower)"] --> PROG["dyigo_tir::Program"]
    PGOFILE["default.pgo or -pgo=file"] --> PROFREAD["dyigo_pgo::Profile::read (crates/pgo)"]
    PROFREAD --> PROFILE["dyigo_pgo::Profile"]
    PROFILE --> HINTS["dyigo_inline::Hints"]
    PROG --> INLINE["dyigo_inline::inline (crates/inline/src/lib.rs)"]
    HINTS --> INLINE
    INLINE --> DEVIRT["devirt::direct_calls (devirt.rs)"]
    DEVIRT --> INLCORE["Inliner over components_for_inlining"]
    INLCORE --> UNUSED["find_unused"]
    UNUSED --> ESC["dyigo_escape::analyze (crates/escape/src/lib.rs)"]
    ESC --> GRAPH["graph.rs: location graph and solve"]
    ESC --> VARIANT["variant.rs: redirect, drop_unused"]
    ESC --> SPLIT["dyigo_inline::split_loops (bounds.rs)"]
    SPLIT --> EMIT["dyigo_emit::emit (crates/emit)"]
    PROFILE --> EMIT
```

When `-O0` is given (`OptLevel::None`), inlining and loop splitting are skipped and no profile is passed on, but `dyigo_escape::analyze` still runs because code generation needs the `Storage` decisions.

## Data flow

1. **Profile loading.** `crates/driver/src/main.rs:Options::profile` resolves `-pgo` (`off`/empty → none, `auto` → `default.pgo` in `Options::dir` when it exists and no test is being built, otherwise the given path), reads the file and calls `crates/pgo/src/lib.rs:Profile::read`. A profile with `total == 0` is discarded; `front_end` also discards it at `-O0`.
2. **Hints.** `front_end` wraps the profile in `crates/inline/src/lib.rs:Hints` together with a closure that maps a source position to a line number via the `SourceMap`.
3. **Devirtualization.** `crates/inline/src/lib.rs:inline` first calls `crates/inline/src/devirt.rs:direct_calls`, so that newly static calls can be inlined in the same pass.
4. **Inlining.** `inline` takes `p.funcs`, computes per-callee call costs (intrinsics in `known`, `internal/abi.NoEscape`, byte-order helpers cost 0, `runtime.throw` 80, others `CALL = 57`), visits the strongly connected components returned by `crates/tir/src/scc.rs:components_for_inlining` in order, and records each component root's cost in `costs`/`full_costs`. It returns `(FuncId, cost)` pairs, which `dyigo inline` prints, then calls `find_unused`.
5. **Escape analysis.** `crates/escape/src/lib.rs:analyze` sets `Program::collecting`, orders components so interface-method targets (`Program::targets`) come before callers where possible (`order`), and runs `Analysis::batch` per batch. Decisions are written into each `Storage`; heap variables get `Var::heap = true`; variants and their new variables are appended and pruned with `crates/escape/src/variant.rs:drop_unused`. With `dyigo escape`, a `Decision` log is printed instead.
6. **Loop splitting.** Unless `-O0` is given, `crates/inline/src/bounds.rs:split_loops` runs after escape analysis, over all functions outside `runtime` and `internal/runtime/...`.
7. **Emit.** `dyigo_emit::emit(p, source, o.level, profile)` receives the program and the profile again; `crates/emit/src/lib.rs` uses the profile, for example, to group hot callers and callees for the linker.

```mermaid
sequenceDiagram
    participant FE as "driver front_end"
    participant PG as "dyigo_pgo"
    participant IN as "dyigo_inline"
    participant ES as "dyigo_escape"
    participant EM as "dyigo_emit"
    FE->>PG: "Profile::read(data)"
    PG-->>FE: "Profile"
    FE->>IN: "inline(p, known, hints)"
    IN->>IN: "devirt::direct_calls, then Inliner, then find_unused"
    IN-->>FE: "Vec of (FuncId, cost)"
    FE->>ES: "analyze(p, None)"
    ES-->>FE: "Storage and Var::heap set"
    FE->>IN: "split_loops(p)"
    FE->>EM: "emit(p, source, level, profile)"
```

## Shared data types

The passes communicate through the TIR `Program` itself (see [Typed Intermediate Representation (TIR)](8-Typed-Intermediate-Representation-TIR.md)); the types below are the optimization-specific vocabulary.

```rust
// crates/pgo/src/lib.rs:Profile
#[derive(Default)]
pub struct Profile {
    /// For each place with calls: the functions called, the most frequent first.
    pub calls: HashMap<String, HashMap<i64, Vec<(String, i64)>>>,
    /// Samples in each line, with those of the functions called there.
    pub lines: HashMap<String, HashMap<i64, i64>>,
    pub total: i64,
    /// The least weight of a call that counts as hot: such calls have 99 % of all weight.
    pub hot: i64,
}
```

Keys are gc function names; the inner `i64` key is a line offset relative to the function's first line, not an absolute line. `calls` lists callees heaviest-first; `hot` is the threshold above which a call gets the larger `MAX_COST_HOT` inlining budget. Accessors are `called`, `call_weight` and `weight`.

```rust
// crates/inline/src/lib.rs:Hints
#[derive(Clone, Copy)]
pub struct Hints<'a> {
    pub profile: &'a dyigo_pgo::Profile,
    pub line: &'a dyn Fn(u32) -> i64,
}
```

`line` converts a TIR position (`u32`) to a source line, so `Hints::called` can compute `line(at) - line(f.pos)` to match the profile's relative lines. Lookups return nothing for functions with `pos == 0` (synthesized code).

```rust
// crates/tir/src/lib.rs:Storage
pub enum Storage {
    #[default]
    Heap,
    /// The frame of the function. An operation in a loop gets the same memory each time.
    Stack,
    /// At this offset in memory of the caller, whose address is the first parameter (variants of functions, see
    /// crates/escape/src/variant.rs).
    Caller(u64),
    /// The operand of a conversion between string and bytes: nothing modifies the result, or
    /// nothing keeps it.
    Shared,
    /// During the escape analysis: the number of the allocation in its function.
    Site(u32),
}
```

Lowering leaves allocations at the default `Heap`; escape analysis temporarily numbers them with `Site` and replaces that with a final `Heap`, `Stack`, `Caller(offset)` or `Shared`. `Caller` only appears in the variant functions of [10.5](10-TIR-Optimizations/10.5-Caller-Allocated-Result-Variants.md).

```rust
// crates/escape/src/lib.rs:Decision
pub struct Decision {
    pub pos: u32,
    pub what: String,
}
```

One line of the `dyigo escape` diagnostic output, comparable with what gc prints under `-m`.

Fields of `crates/tir/src/lib.rs` written by these passes: `Var::heap` ("Outlives its scope. Set by the escape analysis, only if `by_ref`"), `Func::unused` (set by `find_unused`, whose body is then emptied), `Program::collecting` (functions that statically call `runtime.GC`), and `Program::targets` (read by devirtualization and escape ordering).

## Key design decisions

- **Inline before escape analysis, little else.** The TIR inliner exists so that allocations made by small callees become visible to escape analysis and can move to the caller's stack; the budget is deliberately limited ("More than twice that of gc, which keeps compile times short") and LLVM handles general inlining.
- **Bottom-up, library-stable summaries.** Escape analysis summarizes each function's effect on its parameters in `Leaks`, depending only on the function and what it refers to, "so that the code of a library is the same in all programs" (module doc of `crates/escape/src/lib.rs`).
- **Closed world for devirtualization.** Because the whole program is known, the set of types with method tables bounds the targets of an interface call; `reflect.StructOf` used outside `reflect` disables this assumption.
- **Recursive functions are inlined once.** A recursive component root is inlined into others but its own calls remain calls, and bulky recursive functions are not inlined (see the comment in `inline` referencing `design/o2/10-recursive-inlining.md`).
- **Runtime code is treated conservatively.** Loop splitting skips `runtime` and `internal/runtime/...` packages (`in_runtime`), and runtime functions that contain loops are flagged in `keeps` and not inlined into callers outside the runtime (the comment on `has_loop`: loops of other functions are preempted, those of `//go:nosplit` functions must not be).
- **Diagnostics are separate driver commands.** `dyigo inline` and `dyigo escape` set `log_inline`/`log_escape` in `crates/driver/src/main.rs` and quit after printing, mirroring gc's `-m` output for comparison (see [The dyigo Command (Driver)](3-The-dyigo-Command-Driver.md)).

Sources:
- crates/inline/Cargo.toml
- crates/inline/src/lib.rs
- crates/inline/src/devirt.rs
- crates/inline/src/bounds.rs
- crates/escape/Cargo.toml
- crates/escape/src/lib.rs
- crates/escape/src/variant.rs
- crates/escape/src/graph.rs
- crates/pgo/Cargo.toml
- crates/pgo/src/lib.rs
- crates/tir/src/lib.rs
- crates/tir/src/scc.rs
- crates/driver/src/main.rs
- crates/emit/src/lib.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `1bcf467c9`</sub>
