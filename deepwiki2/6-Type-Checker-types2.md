# Type Checker (types2)

<details>
<summary>Relevant source files</summary>

- [`crates/types2/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/Cargo.toml)
- [`crates/types2/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/src/lib.rs)
- [`crates/types2/src/check.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/src/check.rs)
- [`crates/types2/src/types.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/src/types.rs)
- [`crates/types2/src/store.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/src/store.rs)
- [`crates/types2/src/errors.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/src/errors.rs)
- [`crates/types2/src/decl.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/src/decl.rs)
- [`crates/types2/src/mono.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/src/mono.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/main.rs)
- [`design/02-frontend.md`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/design/02-frontend.md)

</details>

The `dyigo-types2` crate is a Rust port of Go's `cmd/compile/internal/types2`, organised as "one module per file of the oracle" (`crates/types2/src/lib.rs`): `check.rs` ports `check.go`, `expr.rs` ports `expr.go`, `unify.rs` ports `unify.go`, and so on, with the same function names so the two code bases can be read side by side (`design/02-frontend.md`). Its only workspace dependency is `dyigo-syntax`; arbitrary-precision constants use `num-bigint`, `num-rational`, `num-traits` and `num-integer` (`crates/types2/Cargo.toml`).

Control enters through `Checker::check_package` (`crates/types2/src/check.rs:check_package`). The driver creates one `Checker` for the whole program (`crates/driver/src/main.rs`, `Checker::new(Config { ignore_branch_errors: true, .. })`) and calls `check_package` once per loaded package, in dependency order, after setting `conf.go_version`, `import_map` and `import_errors` for that package. Data leaves in three forms: the `Checked` value (package handle plus initialization order), the facts accumulated in `Checker::info` (types, definitions, uses, selections, instances), and the error list `Checker::errors`. The same `Checker` is then handed to the gc compatibility checks and to the lowering to TIR, which read its tables directly.

## Components

- [6.1 Checker Core, Objects and Scopes](6-Type-Checker-types2/6.1-Checker-Core-Objects-and-Scopes.md) — the `Checker` state, handle tables (`Ty`, `ObjId`, `ScopeId`, `PkgId`), objects, scopes, the universe, error reporting and the phase driver in `check.rs`.
- [6.2 Declarations, Resolution and Initialization Order](6-Type-Checker-types2/6.2-Declarations-Resolution-and-Initialization-Order.md) — collecting package objects (`resolver.rs`), declaring them with grey/black cycle detection (`decl.rs`, `cycles.rs`), and computing `init_order` (`initorder.rs`).
- [6.3 Type Representation and Predicates](6-Type-Checker-types2/6.3-Type-Representation-and-Predicates.md) — the `Type` enum, named types, type sets, `identical` and other predicates, type strings.
- [6.4 Type Expressions, Signatures and Method Lookup](6-Type-Checker-types2/6.4-Type-Expressions-Signatures-and-Method-Lookup.md) — turning type syntax into types (`typexpr.rs`, `signature.rs`, `struct_.rs`, `interface.rs`) and field/method lookup (`lookup.rs`).
- [6.5 Expressions, Operands and Assignments](6-Type-Checker-types2/6.5-Expressions-Operands-and-Assignments.md) — `Operand`/`Mode`, expression checking, untyped conversion, indexing, literals, assignability.
- [6.6 Calls and Builtin Functions](6-Type-Checker-types2/6.6-Calls-and-Builtin-Functions.md) — call checking, conversions and the predeclared builtins (`call.rs`, `builtins.rs`, `conversions.rs`).
- [6.7 Statements, Range and Returns](6-Type-Checker-types2/6.7-Statements-Range-and-Returns.md) — function bodies (`stmt.rs:func_body`), `range` loops, labels and terminating-statement analysis.
- [6.8 Generics: Instantiation, Inference and Unification](6-Type-Checker-types2/6.8-Generics-Instantiation-Inference-and-Unification.md) — type parameters, substitution, inference, unification, instance deduplication and the `mono.rs` recursion check.
- [6.9 Constant Values and Representation](6-Type-Checker-types2/6.9-Constant-Values-and-Representation.md) — the `Const` value type (`constant.rs`) and representability of constants (`const_.rs`).

## Subsystem diagram

```mermaid
flowchart TD
    Driver["crates/driver/src/main.rs"] -->|"check_package(path, files)"| Check["check.rs: check_files"]
    Syntax["dyigo-syntax AST (File, Expr)"] --> Check
    Check --> Resolver["resolver.rs: collect_objects, sort_objects"]
    Resolver --> Cycles["cycles.rs: direct_cycles"]
    Cycles --> PkgObjs["resolver.rs: package_objects"]
    PkgObjs --> Decl["decl.rs: obj_decl"]
    Decl --> TypExpr["typexpr.rs / signature.rs"]
    Decl --> Expr["expr.rs / call.rs / builtins.rs"]
    Decl -->|"later(func_body)"| Delayed["check.rs: process_delayed"]
    Delayed --> Stmt["stmt.rs: func_body"]
    Stmt --> Expr
    Expr --> Generics["infer.rs / unify.rs / instantiate.rs"]
    Expr --> Const["constant.rs: Const"]
    Delayed --> Cleanup["check.rs: cleanup"]
    Cleanup --> InitOrder["initorder.rs: init_order"]
    InitOrder --> Record["recording.rs: record_untyped"]
    Record --> Mono["mono.rs: monomorph"]
    Mono --> Out["Checked + Checker.info + Checker.errors"]
    Out --> Gccheck["crates/gccheck"]
    Out --> Lower["crates/lower"]
```

## Data flow

1. **Entry.** `crates/types2/src/check.rs:check_package` allocates a new package with `new_package(path, "")`, runs `check_files`, registers the result in `pkg_map` (so later packages can import it), and returns `Checked { pkg, init_order }`, moving `init_order` out of the checker.
2. **Reset and versions.** `check.rs:init_files` clears all per-package state (`obj_map`, `untyped`, `delayed`, `cleaners`, `env`, `mono`, ...), takes the package name from the first file and drops files with a different `package` clause. It compares `conf.go_version` with `GO_CURRENT`, then records a per-file `GoVersion` in `versions`: a version implied by `//go:build` lines before the package clause (`file_version` / `build_version`, a small parser over `&&`, `||`, `!` and parentheses) overrides the package version, but is never lowered below go1.21.
3. **Collect.** `resolver.rs:collect_objects` creates objects and `DeclInfo` records for every package-level declaration; `sort_objects` orders them; `cycles.rs:direct_cycles` reports direct cycles. See [6.2](6-Type-Checker-types2/6.2-Declarations-Resolution-and-Initialization-Order.md).
4. **Declare.** `resolver.rs:package_objects` type-checks each object through `decl.rs:obj_decl`. Objects being declared are pushed on `obj_path` (`check.rs:push` / `pop`, the "grey" colour); dependencies between package-level declarations are recorded by `check.rs:add_decl_dep` into `DeclInfo::deps`, and shared across all variables of an n:1 declaration such as `var a, b = f()`.
5. **Delayed actions.** Work that must wait — notably function bodies (`decl.rs` calls `self.later(move |c| c.func_body(obj, sig, body, None))`) — is queued in `delayed` with the Go version in effect when it was queued (`store.rs:later`). `check.rs:process_delayed(0)` runs the queue, including actions pushed by actions, restoring `env.version` for each.
6. **Cleanup.** `check.rs:cleanup` finishes the types queued in `cleaners`, dispatching on `Type::Named`, `Type::TypeParam`, `Type::Interface` and `Type::Alias`; cleaning can enqueue more.
7. **Finish.** `initorder.rs:init_order` computes package initialization order from `deps`; `resolver.rs:unused_imports` runs unless `conf.disable_unused_import_check`; `recording.rs:record_untyped` writes the final types of untyped expressions kept in `untyped` (`check.rs:remember_untyped`). Only if no error was reported (`had_error`) does `mono.rs:monomorph` look for unbounded recursive instantiation, which monomorphisation could not compile. The package's `go_version` is stored and `complete` set.

Errors never stop the check: `errors.rs:report` appends to `Checker::errors`, sets `had_error`, and suppresses follow-on "invalid operand"/"invalid type" messages once an error exists, so well-formed syntax is still annotated in packages with errors (comment on `check.rs:check_files`).

```mermaid
sequenceDiagram
    participant D as "driver main.rs"
    participant C as "Checker"
    participant G as "gccheck"
    participant L as "lower"
    D->>C: "Checker::new(Config)"
    D->>C: "set conf.go_version, import_map, import_errors"
    D->>C: "check_package(path, files)"
    C->>C: "init_files, collect_objects, package_objects"
    C->>C: "process_delayed, cleanup, init_order"
    C-->>D: "Checked with pkg and init_order"
    D->>G: "dyigo_gccheck::check(c, files, options)"
    D->>L: "Package with id and init_order"
    L->>C: "read info.instances, info.selections, info.defs"
```

## Shared data types

All handles are `u32` newtypes generated by the `handle!` macro in `crates/types2/src/types.rs`; handle `0` is `NIL` and plays the role of a nil pointer. Handle equality is pointer equality, not type identity — `Checker::identical` decides identity (module doc of `types.rs`).

```rust
// crates/types2/src/types.rs:Config
pub struct Config {
    /// E.g. "go1.27"; empty permits everything.
    pub go_version: String,
    pub ignore_func_bodies: bool,
    pub ignore_branch_errors: bool,
    pub disable_unused_import_check: bool,
    /// Declares `assert` and `trace` (DefPredeclaredTestFuncs).
    pub test_funcs: bool,
    pub fake_import_c: bool,
}
```

`Config` is mutated between packages by the driver (`c.conf.go_version = p.go_version.clone()`); the driver itself sets `ignore_branch_errors` because branches are checked by `dyigo_syntax::branches`.

```rust
// crates/types2/src/types.rs:Info
pub struct Info {
    pub types: HashMap<ExprId, TypeAndValue>,
    /// Instantiated functions and types: type arguments and resulting type.
    pub instances: HashMap<Pos, (TyList, Ty)>,
    /// NIL for symbolic variables in type switches and for package clauses.
    pub defs: HashMap<Pos, ObjId>,
    pub uses: HashMap<Pos, ObjId>,
    /// By position: imports without name, type switch clauses, unnamed parameters.
    pub implicits: HashMap<Pos, ObjId>,
    pub selections: HashMap<ExprId, Selection>,
}
```

`Info` holds facts about all packages checked so far. Expressions are keyed by `ExprId`; identifiers by `Pos`, which is unique across files. Nodes created by `check.rs:synthetic_expr` share `ExprId::MAX`, so facts recorded for them are "meaningless but harmless".

```rust
// crates/types2/src/types.rs:DeclInfo
pub struct DeclInfo {
    /// Scope of the file containing the declaration.
    pub file: ScopeId,
    pub version: GoVersion,
    /// Left side of an n:1 variable declaration, or empty.
    pub lhs: Vec<ObjId>,
    pub vtyp: Option<E>,
    pub init: Option<E>,
    /// The init expression is inherited from a previous constant declaration.
    pub inherited: bool,
    pub tdecl: Option<&'static TypeSpec>,
    pub fdecl: Option<&'static FuncDecl>,
    pub deps: HashSet<ObjId>,
}
```

One `DeclInfo` per package-level object lives in `Checker::obj_map` (with `obj_list` giving source order). `deps` is the edge set that `init_order` sorts.

```rust
// crates/types2/src/types.rs:Checked
pub struct Checked {
    pub pkg: PkgId,
    pub init_order: Vec<Initializer>,
}
```

`Initializer { lhs: Vec<ObjId>, rhs: E }` pairs the variables of one initialization with its expression; the driver forwards it unchanged into `dyigo_lower::Package`.

```rust
// crates/types2/src/types.rs:CheckError
pub struct CheckError {
    pub pos: Pos,
    pub msg: String,
    /// Does not prevent compilation from continuing, e.g. an unused variable.
    pub soft: bool,
}
```

The `Checker` struct itself (`crates/types2/src/types.rs:Checker`) splits into program-wide tables — `types: Vec<Type>`, `objs: Vec<Object>`, `scopes: Vec<Scope>`, `pkgs: Vec<Package>`, `pkg_map`, `universe`, the predeclared `any_type`/`error_type`/`comparable_type`, and the instance `ctxt` shared by all packages — and per-package state reset by `init_files` (`pkg`, `obj_map`, `files`, `versions`, `untyped`, `delayed: Vec<(GoVersion, Action)>`, `obj_path`, `cleaners`, `env: Env`, `init_order`, `mono`). Its full definition and the `Env` of the current declaration are covered in [6.1](6-Type-Checker-types2/6.1-Checker-Core-Objects-and-Scopes.md).

## Key design decisions

- **Handles instead of pointers.** Types, objects, scopes and packages are indices into tables owned by `Checker`; `store.rs:Checker::new` seeds each table with a `NIL` entry at index 0 and then calls `define_universe`.
- **One checker per program.** Packages are checked one at a time in dependency order; completed packages stay in `pkgs`/`pkg_map` for later imports, and `Info` accumulates across packages.
- **Faithful port.** Module and function names mirror `types2` so upstream changes can be followed file by file (`design/02-frontend.md`). Checks gc makes outside types2 live in `crates/gccheck`, `crates/syntax/src/branches.rs` and the driver (see [gc Compatibility Checks](7-gc-Compatibility-Checks-gccheck.md)).
- **Per-file language versions.** Version checks use `env.version`, which `process_delayed` restores to the version captured with each delayed action, so a function body is checked under its own file's `//go:build` version.
- **Monomorphisation constraint.** Because code generation fully monomorphises generics, `mono.rs:monomorph` rejects recursive instantiation cycles; see [6.8](6-Type-Checker-types2/6.8-Generics-Instantiation-Inference-and-Unification.md) and [Lowering to TIR](9-Lowering-to-TIR.md).

Sources:
- crates/types2/Cargo.toml
- crates/types2/src/lib.rs
- crates/types2/src/check.rs
- crates/types2/src/types.rs
- crates/types2/src/store.rs
- crates/types2/src/errors.rs
- crates/types2/src/decl.rs
- crates/types2/src/mono.rs
- crates/driver/src/main.rs
- design/02-frontend.md

<sub>Generated by deepwiki-with-muse from `dyigo` @ `1bcf467c9`</sub>
