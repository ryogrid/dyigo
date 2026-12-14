# LLVM Code Generation

<details>
<summary>Relevant source files</summary>

- [`crates/emit/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/emit/src/lib.rs)
- [`crates/emit/src/units.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/emit/src/units.rs)
- [`design/03-codegen.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/03-codegen.md)

</details>

`crates/emit` turns the annotated TIR program — after [8 Lowering to TIR](8-Lowering-to-TIR.md) and [9 Inlining and Escape Analysis](9-Inlining-and-Escape-Analysis.md) — into textual LLVM IR, split into modules that the driver compiles in parallel through `crates/llvm` and links against the runtime ([11 Runtime (dyigo-rt)](11-Runtime-dyigo-rt.md)). The single entry point is `dyigo_emit::emit(p, map, level, profile) -> Modules`: it takes ownership of the `Program`, emits every global, function, type descriptor, and itab as a named definition, adds the program descriptor `@go.program` and a C `main` that calls `rt_start`, and distributes the definitions over modules. Module texts are materialised lazily, one at a time, because they are large; the driver asks for each with `Modules::make(i)` and hands it to `dyigo_llvm::compile`, consulting the object cache by content hash. The design contract — value representation, calling convention, descriptor layout, and the Go semantics LLVM does not share — is `design/03-codegen.md`.

## Components

- [10.1 Emission Units and Static Data](10-LLVM-Code-Generation/10.1-Emission-Units-and-Static-Data.md) — how definitions are collected and split into cacheable modules (`units.rs`), and how globals and constant data are emitted (`data.rs`).
- [10.2 Type Descriptors (rtype)](10-LLVM-Code-Generation/10.2-Type-Descriptors-rtype.md) — `rtype.rs`: `internal/abi`-layout type descriptors, itabs, typelinks, and the absolute-address scheme that replaces gc's module-relative offsets.
- [10.3 Expression and Statement Emission](10-LLVM-Code-Generation/10.3-Expression-and-Statement-Emission.md) — `expr.rs`, `stmt.rs`, `combine.rs`: SSA operands versus big values in memory, control flow, panics, and the explicit checks Go semantics require.
- [10.4 Calls, Runtime Interface and Intrinsics](10-LLVM-Code-Generation/10.4-Calls-Runtime-Interface-and-Intrinsics.md) — `calls.rs`, `runtime.rs`, `intrinsics.ll`: the `swiftcc` calling convention, closure context via `nest`, reflect call wrappers, and functions implemented in hand-written IR.
- [10.5 Write Barriers, Liveness and Lifetimes](10-LLVM-Code-Generation/10.5-Write-Barriers-Liveness-and-Lifetimes.md) — `barrier.rs`, `liveness.rs`, `lifetime.rs`: GC write barriers, clearing dead pointers around collecting calls, and lifetime markers for temporaries and large variables.
- [10.6 The LLVM FFI Crate](10-LLVM-Code-Generation/10.6-The-LLVM-FFI-Crate.md) — `crates/llvm`: parsing, optimising (O3 pipeline), and emitting objects from the textual IR, plus the late word-copy pass.

## Subsystem diagram

```mermaid
flowchart TD
    TIR["TIR Program<br/>(lowered, inlined, escape-analysed)"] --> EMIT["crates/emit/src/lib.rs<br/>emit() / Emit::program()"]
    EMIT --> DATA["data.rs<br/>globals, constants"]
    EMIT --> FUNC["stmt.rs + expr.rs + combine.rs<br/>function bodies"]
    EMIT --> RTYPE["rtype.rs<br/>descriptors, itabs"]
    FUNC --> CALLS["calls.rs + runtime.rs<br/>calls, intrinsics"]
    FUNC --> BAR["barrier.rs / liveness.rs / lifetime.rs<br/>GC cooperation"]
    DATA --> DEFS["defs: BTreeMap of Def<br/>(text, decl, scope)"]
    FUNC --> DEFS
    RTYPE --> DEFS
    CALLS --> DEFS
    DEFS --> UNITS["units.rs<br/>Emit::modules()"]
    UNITS --> MODS["Modules<br/>make(i) on demand"]
    MODS --> LLVM["crates/llvm<br/>dyigo_llvm::compile"]
    LLVM --> OBJ["object files<br/>(driver links with dyigo-rt)"]
```

## Data flow

1. The driver calls `dyigo_emit::emit` with the `Program`, the source map (for positions and debug info), the x86-64 level (`level`, default `ZEN3 = 35`), and the optional PGO profile. Before that, it has already asked `intrinsic_names(level)` which functions the emitter implements itself, so lowering and inlining know their symbols.
2. `Emit::program` emits globals first: each becomes a definition via `global_init`, foreign (C-visible) globals become external declarations, and pointer-containing globals are collected as GC roots. Two globals are patched by the driver beforehand (`runtime.defaultGOROOT`, `internal/cpu.goamd64`); one is patched here (`runtime.disableMemoryProfiling` when nothing reads the memory profile, as gc's linker does).
3. Every non-`unused` function is emitted by `Emit::func`, one at a time, freeing each body as it goes; symbols, captures, and parameters of all functions are retained in a skeleton `Program` because bodies refer to each other. During body emission, type descriptors and itabs are queued on demand (`rtype_queue`, `itabs`) rather than emitted up front.
4. `flush_rtypes` drains the descriptor queue, `reflect_calls` emits the per-signature reflect wrappers if reachable, and `drop_checks` removes stack checks from functions that only call checkless functions and have small frames. The program-level constants are then defined: `@go.roots` (GC roots with type information), `@go.itabs`, `@go.program` (start closure, roots, itabs, typelinks, level, runtime hooks), `@go.zero`, the `rt_type_equal`/`rt_type_hash` helpers, and C `main`.
5. `Emit::call_graph` extracts profile-weighted call edges by symbol for the linker's function ordering. `Emit::modules` (in `units.rs`) groups definitions into units — roughly per package, split by file above `MAX_FUNCS = 300` functions, with the runtime's allocator files forced into one module — decides which functions get internal linkage, which are `available_externally` imports in other modules for LLVM inlining (ThinLTO-style, with a shrinking size limit), and returns `Modules`.
6. The driver iterates the modules in size order, calls `make(i)` to get the IR text (with debug-info metadata spliced in), and compiles each through `crates/llvm`, reusing cached objects for unchanged module text. `dyigo emit-llvm` prints the modules and LLVM's optimised form instead of linking.

## Shared data types

One emitted module, as handed to the LLVM crate (`crates/emit/src/lib.rs:Module`):

```rust
/// An LLVM module.
pub struct Module {
    pub name: String,
    pub ir: String,
}
```

The whole output (`crates/emit/src/units.rs:Modules`):

```rust
/// The modules of a program. Their texts are large, so each is made only when it is wanted.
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

`defs` holds every definition by symbol; a `Unit` is a named list of definition keys plus imported keys whose text is copied in as `available_externally`. `local` functions are rewritten to internal linkage at `make` time, `popular` ones get a raised `function-inline-threshold`. `call_graph` is the only public field besides the methods `len`, `size`, and `make`.

One definition (`crates/emit/src/units.rs:Def`):

```rust
pub(crate) struct Def {
    unit: String,
    /// Taken when its module is made, unless others can import it.
    text: Mutex<String>,
    importable: bool,
    /// What other modules declare.
    decl: String,
    scope: Option<Scope>,
}
```

`text` is the full IR definition, `decl` the declaration other modules emit for it, and `scope` the debug-info record (files, inlined functions, per-instruction locations) that `make` turns into `DISubprogram` metadata. The `Mutex` and the take-once semantics exist because module texts are built on demand, possibly in parallel, and a definition's text is consumed by its home module unless it is importable.

The emitter state (`crates/emit/src/lib.rs:Emit`, abridged):

```rust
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
    cwd: String,
    f: FuncState,
    strings: HashMap<Vec<u8>, String>,
    next: u32,
    rtypes: HashMap<Ty, String>,
    rtype_queue: Vec<Ty>,
    // ... itabs, type ids, results, level, profile, call/frame sizes
}
```

`Emit` owns the program and accumulates definitions; `f` is the per-function emission state (allocas, body text, variable locations, pending write-barrier stores, debug locations), reset for each function. `strings` deduplicates string constants, `rtypes`/`rtype_queue` manage descriptor emission on demand, and `level`/`profile` carry the target and PGO inputs through.

## Key design decisions

- **Textual IR, split for caching.** The emitter produces LLVM IR as text, not through the LLVM C API, and partitions it into modules whose contents depend only on the definitions they contain. Symbols of types, closures, and wrappers are derived from what they stand for, never from a program-wide counter, so a library package's modules are byte-identical across programs and the object cache hits. Cross-module inlining is recovered by importing small functions as `available_externally`, ThinLTO-style.
- **Big values are pointers to immutable memory.** Scalars, strings (`{ptr, i64}`), slices (`{ptr, i64, i64}`), and interfaces (`{ptr, ptr}`) are SSA values or small aggregates; structs and arrays beyond four registers are passed and held by address, in memory nothing modifies during a call, because LLVM eliminates the copies of those but not of first-class aggregates.
- **A private calling convention.** Go functions use `swiftcc` — C's convention plus up to four integer return registers — with the closure object passed as a hidden `nest` context parameter. Nothing outside dyigo observes it, so it is free to differ from gc; C functions can still call Go functions that return little enough.
- **Absolute addresses in descriptors.** gc's `NameOff`/`TypeOff`/`TextOff` are 32-bit module-relative offsets, which LLVM cannot emit across modules; dyigo stores absolute addresses and links programs below 2 GiB, with matching changes in the runtime overlay.
- **Go semantics are explicit, LLVM facts are annotated.** Overflow wraps (no `nsw`), division and bounds checks are explicit cold calls, nil checks are explicit branches that LLVM's ImplicitNullChecks folds into the following access, and FMA contraction is the only fast-math flag. In return the emitter tells LLVM what it knows: `noalias` on big parameters and result memory, invariant loads for itabs, lifetimes for temporaries, `cold` on error constructors. Type-based aliasing is deliberately not used — `unsafe.Pointer` conversions would merge nearly all scalar types.

Sources:
- `crates/emit/src/lib.rs`
- `crates/emit/src/units.rs`
- `design/03-codegen.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
