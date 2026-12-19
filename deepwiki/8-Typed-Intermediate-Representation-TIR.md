# Typed Intermediate Representation (TIR)

<details>
<summary>Relevant source files</summary>

- [`crates/tir/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/tir/Cargo.toml)
- [`crates/tir/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/tir/src/lib.rs)
- [`crates/tir/src/types.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/tir/src/types.rs)
- [`crates/tir/src/scc.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/tir/src/scc.rs)
- [`crates/tir/src/visit.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/tir/src/visit.rs)
- [`crates/tir/src/callers.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/tir/src/callers.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)

</details>

The `dyigo-tir` crate (`crates/tir`) defines TIR, "the typed intermediate representation between the checker and code generation" (module doc of `crates/tir/src/lib.rs`). TIR is **monomorphic**: every type is concrete and interned in one table. Its second rule is that **calls and every other operation with side effects are statements** (`Stmt`), while expressions (`Expr`) "only read memory, allocate, or panic". The lowering hoists calls out of expressions in source order, which fixes Go's order of evaluation the way gc's `order` pass does. The crate itself contains no passes. It is a data model plus small generic helpers. Its only dependencies are `dyigo-syntax` (for the `hash` module, re-exported as `dyigo_tir::hash`, and for `scanner::quote`) and `num-bigint` (for arbitrary-precision integer constants), as `crates/tir/Cargo.toml` shows.

Data enters TIR when the driver calls `dyigo_lower::lower`, which turns the type-checked packages into one `Program` (see [9 Lowering to TIR](9-Lowering-to-TIR.md)). The driver then rewrites that `Program` in place with the inliner and the escape analysis ([10 TIR Optimizations](10-TIR-Optimizations.md)). It leaves TIR when it is moved by value into `dyigo_emit::emit`, which produces LLVM modules ([11 Code Generation (emit)](11-Code-Generation-emit.md)). All of this happens in `crates/driver/src/main.rs:front_end`.

## Components

- [8.1 Program, Functions and Statements](8-Typed-Intermediate-Representation-TIR/8.1-Program-Functions-and-Statements.md): `crates/tir/src/lib.rs`. The `Program` container, `Func`, `Var`, `Global`/`Data`, the expression language (`Expr`, `ExprKind`, operators) and the statement language (`Stmt`, `Callee`, `Link`, `Storage`). It also covers the public module `callers` (`crates/tir/src/callers.rs:known_callers`), which tells for each function whether all its callers are static calls visible in TIR.
- [8.2 Interned Concrete Types](8-Typed-Intermediate-Representation-TIR/8.2-Interned-Concrete-Types.md): `crates/tir/src/types.rs`. The hash-consed `Types` table, where `Ty = u32` and type identity is index equality. It also covers layout, pointer-ness, comparability and type names.
- [8.3 Traversal and Call-Graph Components](8-Typed-Intermediate-Representation-TIR/8.3-Traversal-and-Call-Graph-Components.md): `crates/tir/src/visit.rs` and `crates/tir/src/scc.rs`. These cover operand and child enumeration, the pre-order walkers `walk`/`walk_mut`, the static call graph `callees`, and Tarjan SCCs `components`/`components_for_inlining`.

## Subsystem diagram

```mermaid
flowchart TD
    SYN["crates/syntax (hash, scanner::quote)"] --> TYPES
    subgraph TIR["crates/tir (dyigo-tir)"]
        LIB["lib.rs: Program, Func, Var, Global, Expr, Stmt"]
        TYPES["types.rs: Types, Ty, Kind, Named"]
        VISIT["visit.rs: walk, walk_mut, children, exprs, blocks"]
        SCC["scc.rs: callees, components, components_for_inlining"]
        LIB -->|"Program::types"| TYPES
        VISIT -->|"enumerates parts of"| LIB
        SCC -->|"uses walk and children"| VISIT
    end
    DRV["driver main.rs front_end()"] --> LOWER["crates/lower: lower()"]
    LOWER -->|"builds Program"| LIB
    DRV --> INLINE["crates/inline: inline(), split_loops()"]
    INLINE -->|"rewrites bodies"| LIB
    INLINE -->|"SCC order"| SCC
    DRV --> ESC["crates/escape: analyze()"]
    ESC -->|"sets Var::heap, Storage"| LIB
    ESC -->|"SCC order"| SCC
    DRV --> EMIT["crates/emit: emit(p)"]
    LIB -->|"Program moved by value"| EMIT
```

## Data flow

1. **Construction.** `crates/driver/src/main.rs:front_end` calls `dyigo_lower::lower(&mut c, &pkgs, &known, &asm, ...)`. On success it receives `Ok(mut p)`, a fully populated `dyigo_tir::Program` with `funcs`, `vars`, `globals`, `types`, `start` and the interface `methods`. The driver immediately passes `&p` to `goasm::variables`, which reads the assembly-related fields. For more on this step, see [9 Lowering to TIR](9-Lowering-to-TIR.md).
2. **Inlining.** When `o.opt != OptLevel::None` and escape logging is off, `dyigo_inline::inline(&mut p, &known, hints)` splices callee bodies in as `Stmt::Inlined`. It visits functions in the callees-first order from `crates/tir/src/scc.rs:components_for_inlining`.
3. **Link-time globals.** The driver overwrites `Global::init` of `runtime.defaultGOROOT` with `Data::Str` and of `internal/cpu.goamd64` with `Data::Int`. The source comment says: "cmd/link does this in the oracle."
4. **Escape analysis.** `dyigo_escape::analyze(&mut p, None)` always runs. It processes the SCCs from `crates/tir/src/scc.rs:components`, decides `Var::heap`, and sets the `Storage` of allocating expressions (`Expr::mem`) and statements (the `mem` fields of `Stmt`).
5. **Loop splitting.** With optimisation on, `dyigo_inline::split_loops(&mut p)` rewrites loops once more.
6. **Consumption.** The driver first calls `dyigo_emit::set_optimize(o.opt != dyigo_llvm::OptLevel::None)`, then `dyigo_emit::emit(p, source, o.level, profile)` takes ownership of the `Program` and lowers it to LLVM IR modules.

```mermaid
sequenceDiagram
    participant D as "driver front_end"
    participant L as "dyigo_lower"
    participant I as "dyigo_inline"
    participant E as "dyigo_escape"
    participant M as "dyigo_emit"
    D->>L: "lower(c, pkgs, known, asm, library)"
    L-->>D: "Ok(Program)"
    D->>I: "inline(&mut p, known, hints) if optimising"
    D->>D: "patch Global::init of two globals"
    D->>E: "analyze(&mut p, None)"
    D->>I: "split_loops(&mut p) if optimising"
    D->>M: "set_optimize(opt != None)"
    D->>M: "emit(p, source, level, profile)"
    M-->>D: "Modules"
```

## Shared data types

All entities are addressed by plain `u32` indices into flat vectors of `Program`:

```rust
// crates/tir/src/lib.rs (lines 20-24)
pub type VarId = u32;
pub type FuncId = u32;
pub type GlobalId = u32;
/// Loops, switches and labels that branches refer to; unique in the program.
pub type LabelId = u32;
```

`crates/tir/src/lib.rs:Program` (line 27) is the one value that every middle-end pass receives:

```rust
#[derive(Default)]
pub struct Program {
    /// Go functions that the runtime calls, in the order it expects them.
    pub hooks: Vec<FuncId>,
    /// Functions that generated code or C code calls by their symbols.
    pub called: Vec<FuncId>,
    pub types: Types,
    /// Local variables of all functions.
    pub vars: Vec<Var>,
    pub funcs: Vec<Func>,
    pub globals: Vec<Global>,
    /// Initialises all packages and calls main.main.
    pub start: FuncId,
    /// Globals that assembly uses: assembly may write them (design/goasm/04).
    pub asm_globals: Vec<GlobalId>,
    /// The contents of `go_asm.h` for each package with assembly, by the path given to the assembler (design/goasm/04).
    pub asm_headers: Vec<(String, String)>,
    /// Method sets of the types whose values can be in interfaces, in the order
    /// of `types::method_order`.
    pub methods: dyigo_syntax::hash::HashMap<Ty, Vec<IfaceMethod>>,
    /// For an unnamed interface type and the index of a method: the functions that calls can reach, as
    /// `IfaceMethod::func`, if all are known.
    pub targets: dyigo_syntax::hash::HashMap<(Ty, usize), Vec<FuncId>>,
    /// The functions that call runtime.GC, by static calls; see `liveness.rs` in crates/emit.
    /// Nothing of theirs is on the stack except plain variables.
    pub collecting: dyigo_syntax::hash::HashSet<FuncId>,
}
```

- `vars` holds the locals of **all** functions in one vector. Each `Var` records its `owner` function, and other functions reach it only through `Func::captures`.
- `types` is the interned type table. Every `Ty` stored anywhere else indexes it. See [8.2](8-Typed-Intermediate-Representation-TIR/8.2-Interned-Concrete-Types.md).
- `start` is the synthetic entry that initialises all packages and calls `main.main`. `hooks` and `called` keep runtime- and C-visible functions alive.
- `methods`, `targets` and `collecting` are whole-program facts. Per the field comments, `targets` lists the reachable implementations behind an interface method call, and `collecting` lists the functions that call `runtime.GC` and are used by `liveness.rs` in emit.

Every expression node carries its type and its allocation placement:

```rust
// crates/tir/src/lib.rs:Expr (line 209)
#[derive(Clone, Debug)]
pub struct Expr {
    pub ty: Ty,
    /// Where a panic happens; 0 for that of the expression or statement around it.
    pub pos: u32,
    /// For expressions that allocate: Closure, Concat, Convert, ToIface, New, SliceLit. Index with `Stack` is known to be
    /// in range.
    pub mem: Storage,
    pub kind: ExprKind,
}
```

```rust
// crates/tir/src/lib.rs:Storage (line 90)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

`Storage` defaults to `Heap`, and `Expr::new` builds every expression with `Storage::Heap`. The lowering therefore produces safe heap placement, and the escape analysis is the pass that moves allocations to `Stack`, `Caller` or `Shared`. It uses `Site(n)` only as a temporary numbering while it runs.

Calls are statements (`Stmt::Call { dsts, callee, args, link }`), and their target is a `Callee`. A `Callee` also appears in `Stmt::DeferCallee` and in `Stmt::Forward { wrapper, callee }`, which passes the right to recover from a method wrapper on to a callee that is not static:

```rust
// crates/tir/src/lib.rs:Callee (line 299)
#[derive(Clone, Debug)]
pub enum Callee {
    Static(FuncId),
    /// A func value; nil-checked.
    Value(Expr),
    /// The same if it can only be this function.
    Known(FuncId, Expr),
    /// The interface value and the index of the method in its type.
    Method(Expr, usize),
}
```

`Func`, `Var`, `Global`, `Data`, `ExprKind`, `Stmt` and `IfaceMethod` are quoted and explained in [8.1](8-Typed-Intermediate-Representation-TIR/8.1-Program-Functions-and-Statements.md). `Types`, `Kind` and `Named` are covered in [8.2](8-Typed-Intermediate-Representation-TIR/8.2-Interned-Concrete-Types.md).

## Key design decisions

- **Effects only in statements.** `Stmt::Call` is the only call form, and the doc comment on it says that "simultaneous evaluation is the lowering's business; this is sequential". Expressions can still panic (`Deref` is nil-checked, `Index` is bounds-checked), and their `pos` field records where. `pos = 0` means the position of the enclosing expression or statement.
- **Flat, index-addressed program.** Functions, variables, globals, labels and types are all `u32` ids into vectors of `Program`, so passes can rewrite bodies in place with `walk_mut` without fighting ownership.
- **Concrete types only.** No type parameters survive into TIR. `Ty` equality is type identity for structural types, and named types are nominal ([8.2](8-Typed-Intermediate-Representation-TIR/8.2-Interned-Concrete-Types.md)).
- **Variable facts drive closures and escape.** `Var::by_ref` (`addr_taken || (captured && changed)`) decides whether closures capture a variable by address. `Var::heap` is set by the escape analysis "only if `by_ref`".
- **gc as oracle.** Constants such as `MAX_VARIABLE = 128` and `MAX_FIRST = 32` and the `Link::Escapes`/`NoEscape` variants cite the gc source they mirror, for example `VariableMakeThreshold` and `paramTag` in `cmd/compile/internal/escape`.
- **Constants as static data.** `Expr::data` converts constant expressions, including aggregates of constants, to `Data`, the representation of global initialisers. `Expr::is_const` marks expressions with no effect and a time-independent value.

Sources:
- crates/tir/Cargo.toml
- crates/tir/src/lib.rs
- crates/tir/src/types.rs
- crates/tir/src/scc.rs
- crates/tir/src/visit.rs
- crates/tir/src/callers.rs
- crates/driver/src/main.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
