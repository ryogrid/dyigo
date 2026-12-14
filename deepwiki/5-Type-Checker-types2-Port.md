# Type Checker (types2 Port)

<details>
<summary>Relevant source files</summary>

- [`crates/types2/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/types2/src/lib.rs)
- [`design/02-frontend.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/02-frontend.md)

</details>

`crates/types2` is a port of Go's `cmd/compile/internal/types2` — the type checker inside gc — with one Rust module per file of the oracle and the same function names, so the two can be read side by side and updated together (`crates/types2/src/lib.rs`, `design/02-frontend.md`). It consumes the untyped syntax trees produced by the [syntax frontend](4-Syntax-Frontend.md) and produces, for every expression, recorded facts — type, mode, constant value, implicit conversions, selections, instantiations — in tables indexed by expression id, without mutating the tree. Those facts, plus the checked package's objects and initialization order, are what lowering to TIR ([8 Lowering to TIR](8-Lowering-to-TIR.md)) and the gc-specific checks ([6 gc Checks Outside types2](6-gc-Checks-Outside-types2.md)) build on.

All packages of a program share one `Checker`, and packages are checked in dependency order: the driver constructs a single `Checker` with a `Config` and calls `check_package` once per package (`crates/driver/src/main.rs`, `crates/types2/src/check.rs:Checker::check_package`). Checking a package follows the oracle's phases: collect objects, resolve declarations with cycle detection (grey/black colouring), check function bodies afterwards, then compute initialization order.

## Components

- [5.1 Types, Objects, Scopes and the Universe](5-Type-Checker-types2-Port/5.1-Types-Objects-Scopes-and-the-Universe.md) — the type representation, declared objects, lexical scopes, and the predeclared universe.
- [5.2 Checker Core and Declaration Processing](5-Type-Checker-types2-Port/5.2-Checker-Core-and-Declaration-Processing.md) — the `Checker` state, package checking phases, declaration resolution, cycles, and initialization order.
- [5.3 Expressions, Statements and Calls](5-Type-Checker-types2-Port/5.3-Expressions-Statements-and-Calls.md) — operand checking, assignments, conversions, builtins, calls, and statement checking.
- [5.4 Generics: Inference and Instantiation](5-Type-Checker-types2-Port/5.4-Generics-Inference-and-Instantiation.md) — type parameters, unification, type inference, substitution, and instantiation.
- [5.5 Interfaces and Type Sets](5-Type-Checker-types2-Port/5.5-Interfaces-and-Type-Sets.md) — interface completion, type sets, unions, terms, and method/field lookup.
- [5.6 Constants and Constant Folding](5-Type-Checker-types2-Port/5.6-Constants-and-Constant-Folding.md) — arbitrary-precision constant values and their arithmetic.
- [5.7 Errors, Recording and Type Strings](5-Type-Checker-types2-Port/5.7-Errors-Recording-and-Type-Strings.md) — diagnostics, the recorded-facts tables, and rendering types/expressions for messages.

## Subsystem diagram

```mermaid
flowchart TD
    SYN["crates/syntax: AST + SourceMap"] --> CHK["types2/check.rs: Checker::check_package"]
    LOAD["crates/load: packages in dependency order"] --> CHK
    CHK --> DECL["decl.rs / resolver.rs / cycles.rs: objects and declarations"]
    DECL --> BODY["expr.rs / stmt.rs / call.rs: bodies"]
    BODY --> GEN["infer.rs / unify.rs / instantiate.rs: generics"]
    BODY --> IFACE["interface.rs / typeset.rs: interfaces and type sets"]
    BODY --> CONST["constant.rs / const_.rs: constant folding"]
    CHK --> REC["recording.rs: per-expression facts"]
    REC --> GCC["crates/gccheck: gc checks outside types2"]
    REC --> LOW["crates/lower: lowering to TIR"]
    CHK --> ERR["errors.rs / typestring.rs: diagnostics"]
```

## Data flow

1. The driver creates one `Checker` for the whole program (`Checker::new` with a `Config` and the shared `SourceMap`) and feeds it packages in dependency order via `check_package(path, files)` (`crates/driver/src/main.rs`, `crates/types2/src/check.rs:Checker::check_package`).
2. Declaration processing collects the package's objects into scopes, then resolves declarations on demand with grey/black cycle detection, so types, constants, variables, and functions can reference each other in any order (`crates/types2/src/decl.rs`, `crates/types2/src/resolver.rs`, `crates/types2/src/cycles.rs`).
3. Function bodies are checked after declarations: expressions produce operands with types and modes, assignments and calls are validated, conversions and builtins are resolved, and constant expressions are folded (`crates/types2/src/expr.rs`, `crates/types2/src/stmt.rs`, `crates/types2/src/call.rs`, `crates/types2/src/constant.rs`).
4. Generic instantiations encountered along the way run type inference and unification, and interface types are completed into type sets for satisfaction and identity checks (`crates/types2/src/infer.rs`, `crates/types2/src/unify.rs`, `crates/types2/src/interface.rs`, `crates/types2/src/typeset.rs`).
5. Everything later phases need is recorded in tables keyed by expression id/position rather than written into the AST (`crates/types2/src/recording.rs`); initialization order for package-level variables is computed last (`crates/types2/src/initorder.rs`).
6. Diagnostics accumulate as oracle-worded errors (`crates/types2/src/errors.rs`, `crates/types2/src/typestring.rs`); the driver suppresses duplicates and adds language-version notes, which live outside the checker by design.

## Shared data types

The crate root re-exports the vocabulary the rest of the compiler uses:

```rust
// crates/types2/src/lib.rs
pub use constant::Const;
pub use types::*;
```

- **`Type`** (from `crates/types2/src/types.rs`, re-exported wholesale): the checker's type representation. Where types2 uses pointers, this port uses handles into tables; identity is the structural `identical` of types2 — interfaces compared by computed type set, generic signatures modulo renaming of type parameters, aliases kept for messages. Types are **not** interned here; interning (identity as index equality) happens only in lowering to TIR, where types are complete, concrete, and alias-free.
- **`Const`** (`crates/types2/src/constant.rs`): a compile-time constant value. Integers are arbitrary precision; floats are rationals while small and switch to high-precision floats as `go/constant` does, with the same limits and overflow errors (512-bit integers).
- **`Checker` / `Config`** (`crates/types2/src/check.rs`): the single checker instance shared by all packages of a program and its configuration; the driver sets e.g. `ignore_branch_errors` because label/branch checking is done separately by `crates/syntax/src/branches.rs`.
- **Recorded facts** (`crates/types2/src/recording.rs`): per-expression type, mode, constant value, implicit conversions, selections, and instantiations, indexed by the syntax tree's expression ids.

The module list in `crates/types2/src/lib.rs` is itself the map of the subsystem: roughly fifty modules (`alias`, `assignments`, `builtins`, `call`, `check`, `const_`, `constant`, `context`, `conversions`, `cycles`, `decl`, `errors`, `expr`, `exprstring`, `gcsizes`, `index`, `infer`, `initorder`, `instantiate`, `interface`, `isprint`, `labels`, `literals`, `lookup`, `mono`, `named`, `object`, `operand`, `predicates`, `range`, `recording`, `resolver`, `return_`, `scope`, `signature`, `stmt`, `store`, `struct_`, `subst`, `termlist`, `typeparam`, `types`, `typeset`, `typestring`, `typeterm`, `typexpr`, `under`, `unify`, `union`, `universe`, `validtype`, `version`), each corresponding to a file of the oracle — trailing underscores (`const_`, `return_`, `struct_`) avoid Rust keywords.

## Key design decisions

- **File-by-file port.** Module and function names mirror `cmd/compile/internal/types2` so upstream changes can be ported mechanically and behavior — including exact error text, which tests match — tracks the oracle (`design/02-frontend.md`).
- **Handles, not pointers; structural identity.** Types are referenced by handles into tables, and equality is types2's structural `identical`, not pointer equality. Aliases are preserved through checking so diagnostics can name them; they disappear only at TIR lowering.
- **Facts in side tables.** The AST is never mutated; everything the checker learns is recorded against expression ids, keeping the tree shareable with other phases.
- **One checker per program, dependency order.** Cross-package references resolve against already-checked packages; there is no separate export-data format in this design.
- **Generics end in monomorphisation.** Constraint type sets, core types, unification, and inference are ported from the oracle; at code generation, instantiation is full monomorphisation keyed by generic object plus interned type arguments. Instantiated type names must match gc's format (visible through `reflect` and `%T`), and function-local types in generic code are distinct per instantiation.
- **Language version gating.** Features are gated on the version from `go.mod` or `//go:build` as in the oracle's `version.go` — including per-iteration loop variables (1.22), `new(expr)` (1.26), and Go 1.27 additions: generic methods (which never satisfy interface methods, since interfaces cannot declare them), promoted fields as keys in struct literals, and extended assignability of generic function values.
- **Deliberate exclusions.** Checks gc makes outside types2 live elsewhere: directives, linknames, anonymous interface cycles, incomplete types, and type/stack-frame limits in `crates/gccheck`; labels and branches in the syntax crate; duplicate suppression and version notes in the driver. Stack-frame size here is only an estimate counting the large temporaries gc's walk would create.

Sources:
- `crates/types2/src/lib.rs`
- `design/02-frontend.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
