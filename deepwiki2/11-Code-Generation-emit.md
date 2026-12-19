# Code Generation (emit)

<details>
<summary>Relevant source files</summary>

- [`crates/emit/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/emit/Cargo.toml)
- [`crates/emit/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/lib.rs)
- [`crates/emit/src/units.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/emit/src/units.rs)
- [`crates/emit/src/runtime.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/runtime.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)
- [`crates/emit/src/nonnil.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/nonnil.rs)

</details>

The `dyigo-emit` crate turns a whole, already-optimised TIR `Program` into **textual LLVM IR**, split into many LLVM modules. Its only dependencies are `dyigo-tir` (the input IR), `dyigo-syntax` (positions and the `SourceMap` for debug info, plus hash maps) and `dyigo-pgo` (an optional profile used to order hot call pairs) — see `crates/emit/Cargo.toml`. The crate doc comment states the core representation choice: values of "big" types are represented by a pointer to memory that is never modified afterwards; all other values are SSA operands (`crates/emit/src/lib.rs`).

Control enters through one function, `crates/emit/src/lib.rs:emit`, which the driver calls after escape analysis and loop splitting (`crates/driver/src/main.rs:front_end`). Just before, the driver calls `crates/emit/src/lib.rs:set_optimize` with whether LLVM will optimise (not `-O0`); this global flag decides the attributes `panics()` puts on calls that only panic (`memory(read) noreturn cold` when optimising, only `noreturn cold` at `-O0`, where FastISel would drop such calls). It leaves as a `Modules` value: the driver asks it how many modules there are, how large each is, and calls `Modules::make` to obtain each `Module { name, ir }`, which `crates/driver/src/main.rs:object` hands to the LLVM backend (with an object cache keyed by a hash of the IR text). The driver also calls `crates/emit/src/units.rs:intrinsic_names` early, so that the front end knows which Go functions will be replaced by instructions.

## Components

- [11.1 Emitter Core and Function State](11-Code-Generation-emit/11.1-Emitter-Core-and-Function-State.md) — the `Emit` generator and per-function `FuncState`: `program`, `func`, variable locations, instruction/label helpers, LLVM type mapping and the calling convention.
- [11.2 Modules, Static Data and Read-Only Globals](11-Code-Generation-emit/11.2-Modules-Static-Data-and-Read-Only-Globals.md) — `units.rs` (distributing definitions over modules, debug info), `data.rs` (globals as LLVM constants) and `readonly.rs` (globals nothing writes).
- [11.3 Expression Emission](11-Code-Generation-emit/11.3-Expression-Emission.md) — `expr.rs` and `combine.rs`: values, addresses, comparisons, interface conversions and merged byte loads.
- [11.4 Statement and Control-Flow Emission](11-Code-Generation-emit/11.4-Statement-and-Control-Flow-Emission.md) — `stmt.rs`: assignments, branches, loops, switches, returns.
- [11.5 Runtime Calls, Allocation and Write Barriers](11-Code-Generation-emit/11.5-Runtime-Calls-Allocation-and-Write-Barriers.md) — `runtime.rs` (declarations, `CC`, `ATTRS`, safepoint polls) and `barrier.rs` (allocation and batched write-barrier stores).
- [11.6 Defers, Variable Lifetimes and Liveness](11-Code-Generation-emit/11.6-Defers-Variable-Lifetimes-and-Liveness.md) — `defers.rs` (checkpoints vs. open-coded defers), `lifetime.rs` (frame slot sharing) and `liveness.rs` (clearing dead variables before GC calls).
- [11.7 Type Descriptors and Itabs](11-Code-Generation-emit/11.7-Type-Descriptors-and-Itabs.md) — `rtype.rs`: `internal/abi`-layout type descriptors, type ids and itabs.
- [11.8 Dynamic Calls for reflect](11-Code-Generation-emit/11.8-Dynamic-Calls-for-reflect.md) — `calls.rs`: call wrappers for signatures known only at run time, plus generated equality and hash functions.

## Subsystem diagram

```mermaid
flowchart TD
    DRV["crates/driver main.rs: front_end"] -->|"Program, SourceMap, level, Profile"| EMIT["lib.rs: emit()"]
    EMIT --> PROG["lib.rs: Emit::program"]
    PROG --> RO["readonly.rs: find"]
    PROG --> DATA["data.rs: global_init"]
    PROG --> DEF["defers.rs: analyse"]
    PROG --> IPO["nonnil.rs: checked_on_entry + lib.rs: interprocedural"]
    PROG --> FUNC["lib.rs: Emit::func"]
    FUNC --> LIVE["liveness.rs: dead_variables"]
    FUNC --> LIFE["lifetime.rs: ranges"]
    FUNC --> STMT["stmt.rs"]
    STMT --> EXPR["expr.rs / combine.rs"]
    EXPR --> BAR["barrier.rs + runtime.rs"]
    EXPR --> RT["rtype.rs: rtype, itabs"]
    PROG --> FLUSH["rtype.rs: flush_rtypes"]
    PROG --> REFL["calls.rs: reflect_calls"]
    PROG --> DROP["lib.rs: drop_checks"]
    EMIT --> UNITS["units.rs: Emit::modules"]
    UNITS -->|"Modules"| DRV2["driver main.rs: object / link"]
    DRV2 --> LLVM["LLVM backend"]
```

## Data flow

1. **Entry.** `crates/emit/src/lib.rs:emit` builds an `Emit` with the program, source map, x86-64 level (default `ZEN3` = 35) and profile; it loads the intrinsic table via `units::intrinsics(level)` and sets `reflect_tests` if any function belongs to package `reflect_test`. It then runs `program`, computes `call_graph` from the profile, and returns `self.modules(order)`.
2. **Globals.** `crates/emit/src/lib.rs:Emit::program` first calls `readonly::find`; each non-foreign global is defined through `global_init` as `constant` (if read-only, or `runtime.staticuint64s`) or `global`. Read-only globals up to `MAX_COPY` (4096 bytes) get an `available_externally` declaration so other modules see the value. Writable globals with pointers become GC roots (`Emit::root`).
3. **Per-program analyses.** `defers::analyse` decides which frames need a checkpoint and which can call defers directly; `nonnil::checked_on_entry` records, per function and parameter, whether the parameter is dereferenced before the function can return; `Emit::interprocedural` finds parameters that every caller sets to the same literal (via `dyigo_tir::callers::known_callers` and `constant_args`) and parameters a function never reads, skipping "opaque" functions (external, ABI0, C frames, runtime packages, intrinsics, empty bodies); `no_calls` and `results` are recorded for every function.
4. **Functions.** For each used function, `crates/emit/src/lib.rs:Emit::func` resets `FuncState`, declares externals/intrinsics or ABI0 thunks instead of bodies where applicable, computes `liveness::dead_variables` (skipped in package `reflect` unless `reflect_tests`) and `lifetime::ranges`, unpacks parameters (or emits the literal every caller passes, from `ipo`), sets up the defer frame (`rt_frame_push`, optional `rt_checkpoint`) and emits the body via `stmts`. The finished text is registered with `define_func` together with a debug `Scope`.
5. **Post-passes.** `flush_rtypes` emits queued type descriptors, `reflect_calls` emits dynamic call wrappers, and `drop_checks` finds functions that need no stack check (no unsafe callees and frames within 16 KiB of room).
6. **Program tables.** `program` defines `@go.roots`, `@go.itabs`, `@go.program` (start closure, roots, itabs, typelinks, level, hooks), `@go.zero` and a C `main` that calls `rt_start(ptr @go.program, ...)`.
7. **Modules.** `crates/emit/src/units.rs:Emit::modules` groups definitions into units by package (hashed into several units per package by file, with `runtime` memory files kept in a `.memory` unit) and produces `Modules`; `Modules::make` later renders one unit's IR with imports and debug metadata.

```mermaid
sequenceDiagram
    participant D as "driver front_end"
    participant E as "emit()"
    participant P as "Emit::program"
    participant F as "Emit::func"
    participant U as "Emit::modules"
    D->>D: "set_optimize(opt level is not None)"
    D->>E: "Program, SourceMap, level, profile"
    E->>P: program()
    P->>P: "readonly::find, global_init, defers::analyse"
    P->>P: "nonnil::checked_on_entry, interprocedural"
    P->>F: "func(id, f) for each used Func"
    F-->>P: "define_func(text, decl, Scope)"
    P->>P: "flush_rtypes, reflect_calls, drop_checks"
    E->>E: call_graph()
    E->>U: "modules(order)"
    U-->>D: Modules
    D->>U: "make(i) per module"
    U-->>D: "Module with name and ir"
```

## Shared data types

Every component is an `impl Emit` block in its own file, so the generator and its per-function state are the vocabulary shared by all child pages.

```rust
// crates/emit/src/lib.rs:Loc (line 34)
#[derive(Clone)]
enum Loc {
    /// An alloca holding the variable. Volatile if recovery from a panic reads it.
    Stack { ptr: String, volatile: bool },
    /// An alloca holding a pointer to the variable, on the heap or in the frame of another function. Volatile, so that
    /// recovery finds it, if `FuncState::kept` has it.
    Boxed(String),
}
```

`Loc` is where a TIR variable lives in the function being emitted (`FuncState::vars`). Volatility matters only in functions with a recovery checkpoint.

```rust
// crates/emit/src/lib.rs:Emit (line 116)
pub struct Emit {
    p: Program,
    map: Rc<RefCell<SourceMap>>,
    defs: BTreeMap<String, units::Def>,
    /// Symbols of data emitted so far.
    defined: HashSet<String>,
    unit_sizes: HashMap<String, usize>,
    intrinsics: HashMap<String, String>,
    /// Declarations of functions implemented outside of Go.
    externals: HashMap<String, String>,
    /// The current directory.
    cwd: String,
    f: FuncState,
    strings: HashMap<Vec<u8>, String>,
    next: u32,
    rtypes: HashMap<Ty, String>,
    rtype_queue: Vec<Ty>,
    type_ids: HashMap<Ty, String>,
    /// Number of types by hash.
    type_names: HashMap<u128, u32>,
    itabs: HashMap<(Ty, Ty), String>,
    static_itabs: Vec<String>,
    /// The caches of assertions to interfaces, which point to tables on the heap (design/o3/04-assertion-caches.md).
    assert_sites: Vec<String>,
    zero_size: u64,
    ntypelinks: usize,
    /// Result types of all functions.
    results: Vec<Vec<Ty>>,
    /// Functions without any calls that tracebacks could show.
    no_calls: Vec<bool>,
    level: u8,
    profile: Option<Profile>,
    /// What `big` has found.
    bigs: RefCell<HashMap<Ty, bool>>,
    /// Calls and the size of the frame, see `drop_checks`.
    calls: HashMap<String, (HashSet<String>, u64)>,
    defers: defers::Defers,
    /// For each function and parameter: dereferenced before the function can return (nonnil.rs).
    checked: Vec<Vec<bool>>,
    /// For each function and parameter: the literal that every caller passes, and whether the function reads it at all.
    ipo: (Vec<Vec<Option<Expr>>>, Vec<Vec<bool>>),
    /// Are reflect's own tests in the program? Only they set `reflect.callGC`.
    reflect_tests: bool,
}
```

- `defs` is the single sink for everything emitted: functions, data, `main`, runtime helpers — keyed by symbol and later partitioned by `units.rs`.
- `f: FuncState` is replaced at the start of every `Emit::func` and taken back at its end; it holds the allocas and body text, the current block, variable locations, write-barrier batching (`pending`), debug positions and inlines, and per-function flags such as `resumable`, `attributed` and `open`. Its full definition is quoted on [11.1](11-Code-Generation-emit/11.1-Emitter-Core-and-Function-State.md).
- `rtypes`, `rtype_queue`, `type_ids`, `itabs`, `static_itabs`, `assert_sites` belong to [11.7](11-Code-Generation-emit/11.7-Type-Descriptors-and-Itabs.md); `calls` feeds `drop_checks`; `defers` is the result of `defers::analyse`.
- `checked` comes from `nonnil::checked_on_entry`: after a call returns, arguments for such parameters are known non-nil (tracked per function in `FuncState::after_calls`, up to the end of the statement list or the next label), so later nil checks on them are skipped. `ipo.0` holds the constant literal per parameter (substituted for the parameter in `Emit::func`), `ipo.1` marks parameters never read. `reflect_tests` lets liveness run in `reflect` only when reflect's own tests are linked, because only they set `reflect.callGC`.

```rust
// crates/emit/src/lib.rs:Effects (line 182)
/// What a call of the runtime does to memory: it reads any; it writes nothing the program sees, or only through its pointer arguments.
#[derive(Clone, Copy)]
pub(crate) enum Effects {
    Read,
    Hidden,
    Args,
}
```

`Emit::effects` maps these to LLVM `memory(...)` call-site attributes, but only when `FuncState::attributed` is set, i.e. outside `runtime`, `sync`, `internal/sync`, `unique`, `weak` and `internal/runtime/*`, `runtime/*`.

```rust
// crates/emit/src/lib.rs:Module (line 192)
/// An LLVM module.
pub struct Module {
    pub name: String,
    pub ir: String,
}
```

```rust
// crates/emit/src/units.rs:Modules (line 323)
pub struct Modules {
    units: Vec<Unit>,
    defs: BTreeMap<String, Def>,
    intrinsics: HashMap<String, String>,
    externals: HashMap<String, String>,
    runtime: HashMap<String, &'static str>,
    /// Functions that only their own module refers to. LLVM can remove them, and knows all their calls.
    local: dyigo_syntax::hash::HashSet<String>,
    /// Functions that very many others call.
    popular: dyigo_syntax::hash::HashSet<String>,
    /// Calls by symbols, with weights from a profile.
    pub call_graph: Vec<(String, String, i64)>,
}
```

```rust
// crates/emit/src/units.rs:Def (line 10)
pub(crate) struct Def {
    unit: String,
    /// Taken when its module is made, unless others can import it.
    text: Mutex<String>,
    importable: bool,
    /// What other modules declare.
    pub(crate) decl: String,
    scope: Option<Scope>,
}
```

`Modules` is the crate's output: `len`, `size` and `make` are its public API, and `call_graph` is read by the driver's linker step. A `Def`'s `text` sits behind a `Mutex` because `make` takes it (the text "can be had only once") so modules can be produced in parallel; `importable` small functions are copied into other modules instead.

## Key design decisions

- **Text, not an LLVM API.** All output is `String` IR built with `format!`; the backend parses it per module (`crates/driver/src/main.rs:object`).
- **Big values live in memory.** `Emit::big` treats arrays and structs needing more than four registers as big; they are passed by pointer to immutable memory.
- **Calling convention.** Go functions use `swiftcc` with a `ptr nest` context argument (`runtime.rs:CC`, `Emit::func`), and carry `split-stack` and frame-pointer attributes (`runtime.rs:ATTRS`); non-runtime functions get the `gc "statepoint-example"` strategy so loops receive safepoint polls (`runtime.rs:GC`).
- **Parallel and cacheable modules.** Functions are grouped by package and source file, and each gets its own `.text.go.<hash>` section so the linker can drop unused code (`Emit::func`).
- **LLVM value hints.** Parameters and results of functions with a Go body are declared `noundef` (except words packed from structs, whose padding is undefined; disabled by `DYIGO_NO_NOUNDEF`), and pointers to pointer-holding structs of 8 to 512 bytes get `dereferenceable_or_null(size) align` attributes and load metadata (`Emit::deref_size`, `Emit::deref_hint`; disabled by `DYIGO_NO_DEREF`).
- **Huge, loop-free functions** (body over 2 MiB of text) are marked `optnone noinline`, since they are table initialisers that run once.
- **Profile use.** With a PGO profile, `Emit::call_graph` returns weighted caller/callee symbol pairs for the linker to place hot pairs together.

Sources:
- crates/emit/Cargo.toml
- crates/emit/src/lib.rs
- crates/emit/src/units.rs
- crates/emit/src/runtime.rs
- crates/driver/src/main.rs
- crates/emit/src/nonnil.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
