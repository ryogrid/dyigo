# Lowering to TIR

<details>
<summary>Relevant source files</summary>

- [`crates/lower/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/Cargo.toml)
- [`crates/lower/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/src/lib.rs)
- [`crates/lower/src/types.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/src/types.rs)
- [`crates/lower/src/link.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/src/link.rs)
- [`crates/lower/src/stat.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/src/stat.rs)
- [`crates/lower/src/rangefunc.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/src/rangefunc.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/main.rs)
- [`crates/driver/src/goasm.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/goasm.rs)

</details>

The `dyigo-lower` crate turns type-checked Go packages into one whole-program TIR `Program` (see [8 Typed Intermediate Representation (TIR)](8-Typed-Intermediate-Representation-TIR.md)). Its crate doc names the jobs: "monomorphisation, implicit conversions, order of evaluation, closures, static initialisation", with gc's `cmd/compile/internal/{noder,walk,rangefunc,staticinit}` as the reference ("oracle"). It depends only on `dyigo-syntax`, `dyigo-types2` and `dyigo-tir` (plus `num-bigint`/`num-traits` for constants), per `crates/lower/Cargo.toml`.

Control enters through the single public function `crates/lower/src/lib.rs:lower`, called by the driver in `crates/driver/src/main.rs:front_end` after type checking ([6 Type Checker (types2)](6-Type-Checker-types2.md)) and loading of assembly definitions. The input is the mutable `Checker` (all types, objects and recorded facts), the packages in dependency order, the set of intrinsic names that code generation implements, and an `Assembly` summary. On success it returns `Ok(Program)`; any `unsupported:` diagnostics come back as `Err(Vec<Error>)`. The driver then frees the front end and passes the `Program` to inlining and the other passes ([10 TIR Optimizations](10-TIR-Optimizations.md)) and to code generation ([11 Code Generation (emit)](11-Code-Generation-emit.md)).

## Components

- [9.1 Lowering Driver and Package Functions](9-Lowering-to-TIR/9.1-Lowering-Driver-and-Package-Functions.md) — `lib.rs`: the `Lower` state, `program`, package `init` functions, `go.start`, the work queue of function instances, ABI0 glue for Go assembly, and the statement and variable builders.
- [9.2 Type Translation and Method Sets](9-Lowering-to-TIR/9.2-Type-Translation-and-Method-Sets.md) — `types.rs`: checker types to concrete TIR types under a type-argument `Env`, method sets, and the liveness of methods reachable through interfaces.
- [9.3 Expressions and Builtins](9-Lowering-to-TIR/9.3-Expressions-and-Builtins.md) — `expr.rs`, `builtin.rs`, `konst.rs`: expressions with explicit order of evaluation, implicit conversions, predeclared functions, `unsafe`, and constants.
- [9.4 Calls, Closures, go and defer](9-Lowering-to-TIR/9.4-Calls-Closures-go-and-defer.md) — `call.rs`: calls, function and method values, closures and their captures, `go` and `defer`.
- [9.5 Statements and Range-over-Func](9-Lowering-to-TIR/9.5-Statements-and-Range-over-Func.md) — `stmt.rs`, `rangefunc.rs`: statements, labels and jumps, and the rewrite of range-over-func loops into function literals.
- [9.6 Static Initialization and Linknames](9-Lowering-to-TIR/9.6-Static-Initialization-and-Linknames.md) — `stat.rs`, `link.rs`: package variables initialised as static data, `//go:embed`, `//go:linkname` and other directives, and Go functions the runtime needs.

## Subsystem diagram

```mermaid
flowchart TD
    DRV["crates/driver/src/main.rs front_end"]
    CHK["dyigo-types2 Checker"]
    ASM["crates/driver/src/goasm.rs definitions"]
    LOWER["lib.rs lower / program"]
    LINK["link.rs collect_links, runtime_functions"]
    INIT["lib.rs package_init"]
    STAT["stat.rs static_data, embed"]
    START["go.start function"]
    QUEUE["lib.rs queue of instances"]
    BODY["lib.rs func_body"]
    STMT["stmt.rs / rangefunc.rs"]
    EXPR["expr.rs / builtin.rs / konst.rs"]
    CALL["call.rs"]
    TYPES["types.rs to_c, live_type, live_methods"]
    PROG["dyigo-tir Program"]
    OPT["inline and later passes"]

    DRV --> CHK
    DRV --> ASM
    CHK --> LOWER
    ASM --> LOWER
    LOWER --> LINK
    LOWER --> INIT
    INIT --> STAT
    INIT --> EXPR
    LOWER --> START
    START --> QUEUE
    QUEUE --> BODY
    BODY --> STMT
    STMT --> EXPR
    EXPR --> CALL
    CALL -->|"func_instance"| QUEUE
    EXPR --> TYPES
    TYPES -->|"methods via interfaces"| QUEUE
    BODY --> PROG
    PROG --> OPT
```

## Data flow

1. **Entry.** `crates/driver/src/main.rs:front_end` builds `dyigo_lower::Package` values in `check` (id, files, `init_order`, embedded files), gets the `Assembly` from `goasm::definitions`, and calls `crates/lower/src/lib.rs:lower`, which constructs `Lower` and runs `Lower::program`.
2. **Indexing.** `program` records every `FuncDecl` by object together with whether its file predates Go 1.22 (`GoFile::old_loops`), numbers `init` functions per package, numbers types declared inside functions (`number_types`), reads directives (`link.rs:collect_links`) and registers the Go functions generated code and the runtime call (`link.rs:runtime_functions`).
3. **Package initialisation.** For each package in dependency order, `package_init` creates a `<path>.init` function. It stores embedded data (`stat.rs:embed`) and lowers each `t2::Initializer`: when the value has no side statements and `stat.rs:static_data` can express it, it becomes the global's `Data` initialiser; otherwise an `Assign` is emitted. The function is kept only if non-empty, followed by the user `init` functions.
4. **Program start.** `program` creates `go.start`, which calls all init functions, then `runtime.rtInitDone`, then `main.main` (or, for a library build, instantiates every non-generic function with a body in the last package).
5. **Assembly glue.** `asm_references` gives Go functions called from assembly an ABI0 entry (`abi0_entry`); `asm_headers` produces the `go_asm.h` text for packages with assembly; bodyless functions that assembly defines get a body from `abi0_call`.
6. **Work loop.** Function instances are requested with `func_instance(obj, targs)`, which deduplicates by `(origin object, type arguments)` and pushes `(FuncId, ObjId, Rc<Env>)` onto `queue`. The loop in `program` pops the queue into `func_body`; when it is empty it processes `iface_queue` with `types.rs:live_type`; when that is empty too, `types.rs:live_methods` compiles methods that became callable through interfaces, and the loop stops once nothing new appears.
7. **Function bodies.** `func_body` installs the instance's `Env`, sets directive flags from `Links`, opens a `FuncCtx` (`enter`), creates parameters (`signature`), lowers the body (`body` → `stmt.rs:stmts`) and stores the finished statement list (`leave`). Expressions push their side effects as statements through `push`/`begin`/`finish` and return the remaining `TE`.

```mermaid
sequenceDiagram
    participant D as "driver front_end"
    participant L as "Lower program"
    participant Q as "queue"
    participant B as "func_body"
    participant T as "types.rs"
    D->>L: lower(checker, packages, known, asm, library)
    L->>L: collect_links, runtime_functions
    L->>L: package_init per package
    L->>Q: func_instance(main.main)
    Q->>B: pop (FuncId, ObjId, Env)
    B->>Q: func_instance for callees
    B->>T: need types converted to interfaces
    T->>Q: live_methods queues method wrappers
    L-->>D: Ok(Program) or Err(errors)
```

## Shared data types

The input package, as the driver hands it over:

```rust
// crates/lower/src/lib.rs:Package (line 24)
pub struct Package {
    pub id: t2::PkgId,
    pub files: Vec<&'static File>,
    pub init_order: Vec<t2::Initializer>,
    /// Names and contents of the files for variables with `//go:embed`, by the position of
    /// their declaration.
    pub embeds: Vec<(Pos, Vec<(String, Vec<u8>)>)>,
}
```

`init_order` is the checker's initialisation order for package variables; `package_init` walks it verbatim. `files` are `'static` because the loader leaks syntax trees, which the driver frees after lowering.

```rust
// crates/lower/src/lib.rs:Assembly (line 35)
#[derive(Default)]
pub struct Assembly {
    pub defs: dyigo_syntax::hash::HashSet<String>,
    pub refs: Vec<String>,
    /// The packages with assembly, as the assembler names them ("main" for package main).
    pub packages: Vec<String>,
}
```

`defs` are `path.name` symbols assembly defines (bodyless Go functions found here get an ABI0 call body instead of an error); `refs` are Go symbols assembly uses.

```rust
// crates/lower/src/lib.rs:Env (line 47)
pub(crate) struct Env {
    /// Distinguishes environments in caches; 0 if there are no type arguments.
    key: u32,
    map: HashMap<t2::Ty, Ty>,
}
```

`Env` maps type-parameter handles to concrete TIR types; it is what makes lowering a monomorphiser. `key` feeds the `type_cache` key `(u32, t2::Ty)`, so the same checker type is translated separately per environment.

```rust
// crates/lower/src/lib.rs:FuncCtx (line 78)
pub(crate) struct FuncCtx {
    id: FuncId,
    /// Stack of statement lists under construction.
    blocks: Vec<Vec<Stmt>>,
    /// Position in force at the end of the innermost list; 0 if not known.
    at: Pos,
    /// Set for the body of a range-over-func loop.
    range: Option<rangefunc::RangeBody>,
    /// Index in `fx` of the source-level function this is a part of: itself
    /// except for bodies of range-over-func loops and thunks.
    real: usize,
    targets: Vec<Target>,
    labels: HashMap<String, LabelId>,
    /// The number of loops around the current point.
    depth: u32,
    /// File version before 1.22: loop variables are shared by all iterations.
    old_loops: bool,
}
```

`Lower::fx` is a stack of these; closures and range-over-func bodies push a new one. `leave` asserts that exactly one block remains and stores it as the function body. `push` inserts a `Stmt::At(pos)` whenever the source position changes.

```rust
// crates/lower/src/lib.rs:Jump (line 61)
pub(crate) enum Jump {
    Break(LabelId),
    Continue(LabelId),
    Goto(LabelId),
    /// Ends the range-over-func loop whose body is the function of that depth.
    EndRange,
    Return,
}
```

`Jump` and `Target` (label, break target, optional continue target) describe how control leaves a statement; the range-over-func rewrite in [9.5](9-Lowering-to-TIR/9.5-Statements-and-Range-over-Func.md) needs them because a jump out of a loop body becomes a code returned from a function literal.

The `Lower` struct itself (`crates/lower/src/lib.rs:Lower`, line 97) holds the checker, the `Program` under construction, caches (`type_cache`, `named`, `instances`, `globals`, `direct_methods`), the work lists (`queue`, `iface_queue`), `Links` from `link.rs`, `Live` from `types.rs`, and per-function state (`fx`, `vars`, `var_depths`, `at`, `next_label`). Its field-by-field walkthrough is in [9.1](9-Lowering-to-TIR/9.1-Lowering-Driver-and-Package-Functions.md).

## Key design decisions

- **Whole-program and demand-driven.** Only functions reachable from `go.start` (or every function of the last package in a library build) are lowered; generic functions are instantiated per distinct type-argument list in `func_instance`.
- **Interface method liveness is a fixpoint.** A method is compiled only when a type is converted to an interface and some interface type in the program has a method with the same name and signature, or when reflection's `Method`/`MethodByName` is reachable, in which case all exported methods are kept (`types.rs:live_methods`). The ready list is sorted so output is deterministic for the object cache.
- **Effects become statements.** Lowering an expression pushes its calls and other effects into the current statement list and returns a pure remainder; `temp` materialises values that must be reused.
- **Capture is discovered on use.** `Lower::var` marks a variable `captured` and adds it to the `captures` of every enclosing closure between the use and the owner, and updates its `changed` flag (assignments before the first capture are ignored unless the code can run again, per the escape-analysis oracle comment).
- **Symbols follow gc.** Symbol names use `path.Type.method`, `path.(*Type).method`, `init.N` and instance suffixes like `name[T1,T2]`; `new_func` appends `#n` on collisions; `path_to_prefix` mirrors `cmd/internal/objabi.PathToPrefix`.
- **Unsupported features are errors, not panics.** `unsupported` collects deduplicated `unsupported: ...` errors (for example a bodyless function that neither assembly, the runtime nor an intrinsic implements); in library builds these errors are cleared.

Sources:
- crates/lower/Cargo.toml
- crates/lower/src/lib.rs
- crates/lower/src/types.rs
- crates/lower/src/link.rs
- crates/lower/src/stat.rs
- crates/lower/src/rangefunc.rs
- crates/driver/src/main.rs
- crates/driver/src/goasm.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
