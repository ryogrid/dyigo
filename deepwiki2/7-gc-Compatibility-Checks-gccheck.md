# gc Compatibility Checks (gccheck)

<details>
<summary>Relevant source files</summary>

- [`crates/gccheck/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/gccheck/Cargo.toml)
- [`crates/gccheck/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/gccheck/src/lib.rs)
- [`crates/gccheck/src/directives.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/gccheck/src/directives.rs)
- [`crates/gccheck/src/decls.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/gccheck/src/decls.rs)
- [`crates/gccheck/src/walk.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/gccheck/src/walk.rs)
- [`crates/syntax/src/ast.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/src/ast.rs)
- [`crates/syntax/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/src/lib.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/main.rs)
- [`crates/driver/src/embed.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/embed.rs)
- [`crates/lower/src/stat.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/src/stat.rs)

</details>

The `dyigo-gccheck` crate (library name `dyigo_gccheck`) reproduces the compile-time errors that Go's reference compiler `cmd/compile` (called "the oracle" in the code) reports **outside of `types2`**: errors in `//go:` directives and linknames, constructs the compiler's later phases cannot compile, and limits on type sizes and stack frames (module doc of `crates/gccheck/src/lib.rs`). It depends only on `dyigo-syntax` and `dyigo-types2` (`crates/gccheck/Cargo.toml`), so it sees the parsed AST and the type checker's results but nothing from lowering or code generation.

Control enters from the driver at three points, all in `crates/driver/src/main.rs`: `directives` runs on each parsed non-std file before type checking, `import_error` validates import paths before `Checker::check_package`, and `check` runs after a package type-checked without any error. Output leaves as a plain `Vec<Error>` that the driver merges into its error list and reports. One helper, `embed_patterns`, is also reused by `crates/driver/src/embed.rs` to split `//go:embed` arguments when collecting embedded files.

## Components

- [7.1 Directives, Linknames and Embed Patterns](7-gc-Compatibility-Checks-gccheck/7.1-Directives-Linknames-and-Embed-Patterns.md) — syntactic classification of `//go:` pragmas (`directives.rs`), declaration-aware checks of flags, `//go:embed` and `//go:linkname` (`decls.rs`), duplicate-symbol detection, and the shared AST walker (`walk.rs`).
- [7.2 Type, Size and Frame Limits](7-gc-Compatibility-Checks-gccheck/7.2-Type-Size-and-Frame-Limits.md) — interface cycles and not-in-heap type arguments (`types.rs`), gc's size/alignment computation and its limits (`sizes.rs`), not-in-heap allocations (`notinheap.rs`) and the 1 GiB stack-frame estimate (`frames.rs`).
- `crates/gccheck/src/lib.rs` itself — the public entry points `check`, `import_error`, the `Options` type, the `Linknames` alias and the shared predicate `is_not_in_heap`.

## Subsystem diagram

```mermaid
flowchart TD
    PARSER["dyigo_syntax parser: File with pragmas"] --> DIRS["directives.rs: directives()"]
    DRV["driver main.rs"] --> DIRS
    DRV --> IMP["lib.rs: import_error()"]
    IMP -->|"c.import_errors"| TC["types2 Checker::check_package"]
    TC --> CHK["lib.rs: check()"]
    CHK --> TYPES["types.rs: interface_cycles, type_arguments, declared_types"]
    CHK --> DECLS["decls.rs: check()"]
    CHK --> SIZES["sizes.rs: check()"]
    DECLS -->|"Linknames"| REDECL["decls.rs: redeclared_symbols()"]
    CHK --> NIH["notinheap.rs: check()"]
    CHK --> FRAMES["frames.rs: check()"]
    TYPES --> ISNIH["lib.rs: is_not_in_heap()"]
    NIH --> ISNIH
    WALK["walk.rs: preorder AST walk"] --> DECLS
    WALK --> NIH
    WALK --> FRAMES
    EMBED["driver embed.rs: embeds()"] --> EP["directives.rs: embed_patterns()"]
    DIRS --> ERRS["Vec of Error to driver report"]
    CHK --> ERRS
```

## Data flow

1. **Per-file directive pass.** For every file of a package with `!p.in_std`, the driver calls `dyigo_gccheck::directives(f, &map)` next to `dyigo_syntax::branches::check_branches` (`crates/driver/src/main.rs`). `crates/gccheck/src/directives.rs:directives` parses each `Pragma` into a `Directive`, reports malformed arguments, and reports flag or embed directives whose `owner` is `None` as misplaced. Only errors starting with `"syntax error"` stop the driver here; the rest are reported together with type-checker errors.
2. **Import-path validation.** Before type checking each non-std package, the driver calls `crates/gccheck/src/lib.rs:import_error(path, pkg)` for every import and stores any message in `c.import_errors`. It rejects importing `"main"`, importing the package being compiled, absolute paths, and non-canonical paths (compared against the private `clean`, a `path.Clean` for relative paths).
3. **Package checks.** If the package is not in std, the type checker added no errors, and no earlier parser error exists (`clean`), the driver builds `dyigo_gccheck::Options` and calls `crates/gccheck/src/lib.rs:check`. That function runs three type phases from `types.rs` in order and returns at the first phase that produced errors.
4. Next it runs `decls::check` (which returns the package's valid `Linknames`) and `sizes::check`; if either produced errors, it returns them.
5. Finally it runs `decls::redeclared_symbols` with the collected linknames, then `notinheap::check` and `frames::check`, and returns everything accumulated.
6. **Embed reuse.** Independently, `crates/driver/src/embed.rs:embeds` calls `dyigo_gccheck::embed_patterns` on each `//go:embed` pragma's arguments to resolve files, skipping directives whose errors gccheck already reports.

```mermaid
sequenceDiagram
    participant DRV as "driver main.rs"
    participant LIB as "gccheck lib.rs"
    participant TY as "types.rs"
    participant DC as "decls.rs"
    participant SZ as "sizes.rs"
    participant LATE as "notinheap.rs and frames.rs"
    DRV->>LIB: directives(f, map) per non-std file
    DRV->>LIB: import_error(path, pkg) per import
    DRV->>LIB: check(c, files, Options)
    LIB->>TY: interface_cycles, type_arguments, declared_types
    TY-->>LIB: errors (return early if any)
    LIB->>DC: check(c, files, o, errors)
    DC-->>LIB: Linknames
    LIB->>SZ: check(c, files)
    SZ-->>LIB: errors (return early if any)
    LIB->>DC: redeclared_symbols(c, files, linknames)
    LIB->>LATE: check(c, files)
    LIB-->>DRV: Vec of Error
```

## Shared data types

`crates/gccheck/src/lib.rs:Options` (line 25) — the per-package configuration passed by the driver:

```rust
pub struct Options<'a> {
    /// The language version of the package, e.g. "go1.27".
    pub lang: &'a str,
    /// All functions must have bodies.
    pub complete: bool,
}
```

- `lang` comes from the package's `go_version`; `decls.rs` uses it for the `go:embed requires go1.16 or later` check.
- `complete` is set by the driver to `o.complete` only for the last package compiled (`out.len() + 1 == count`); when true, `decls.rs:function` reports "missing function body" for any body-less function that is not a linkname target. `init` is always checked.

`crates/gccheck/src/lib.rs:Linknames` (line 53) — the bridge between the linkname checks and the duplicate-symbol check:

```rust
/// Symbols given by linkname directives.
type Linknames = HashMap<ObjId, String>;
```

It maps a package-level object (`types2::ObjId`) to the linker symbol its `//go:linkname` gives it. `decls::check` builds it, consults it when excusing body-less functions, and `redeclared_symbols` uses it to find two definitions of one symbol.

`crates/gccheck/src/directives.rs:Directive` (line 37) — what the syntactic pass keeps of a pragma for the declaration-level pass:

```rust
pub enum Directive {
    Flag(Flags),
    Embed,
    Linkname { verb: &'static str, local: String, remote: Option<String> },
    Nothing,
}
```

`Flags` is a `u32` bit set (`NOESCAPE`, `NOSPLIT`, `SYSTEMSTACK`, `UINTPTR_KEEP_ALIVE`, `UINTPTR_ESCAPES`, `GO_BUILD`, plus private bits); `FUNC` is `!GO_BUILD`, the flags only functions may carry.

`crates/syntax/src/ast.rs:Pragma` (line 248) — the parser's input to the directive pass:

```rust
pub struct Pragma {
    /// Position after the `//`, as the oracle reports it.
    pub pos: Pos,
    /// From "go:" on.
    pub text: String,
    /// Only white space precedes the comment on its line.
    pub blank: bool,
    /// Position of the package name or declaration that accepts the pragma;
    /// `None` if it is misplaced.
    pub owner: Option<Pos>,
}
```

`owner` is the link the parser establishes; `None` is what makes a flag or embed directive "misplaced".

`crates/gccheck/src/walk.rs:Node` — the unit visited by the preorder walker used by several checks:

```rust
pub enum Node {
    /// `true` for declarations in functions.
    Decl(&'static Decl, bool),
    Stmt(&'static Stmt),
    Expr(&'static Expr),
}
```

All checks report `dyigo_syntax::Error` (`crates/syntax/src/lib.rs`), a `pos: Pos` plus `msg: String`, so the driver can merge them with parser and type-checker errors without conversion.

## Key design decisions

- **Phase order mirrors gc.** The module doc says the oracle stops between phases when errors exist; `check` reproduces this with early returns, so a program with an interface cycle never reports size or frame errors. Callers follow the same rule by invoking `check` only on error-free packages.
- **Std is exempt.** The driver never runs `directives` or `check` on `in_std` packages, and `directives.rs` is documented as a port for packages outside the standard library on amd64.
- **Not-in-heap detection is centralized.** `lib.rs:is_not_in_heap` recognizes the marker type `internal/runtime/sys.nih` through aliases, arrays and struct fields; both `types.rs` and `notinheap.rs` call it.
- **No dependency on later phases.** Size and frame limits are computed from `types2` information in `sizes.rs` and `frames.rs` rather than from TIR or LLVM, so the diagnostics are available before lowering. `crates/lower/src/stat.rs` relies on this, noting that some declarations are "errors that gccheck reports".

See also: [6 Type Checker (types2)](6-Type-Checker-types2.md), [3 The dyigo Command (Driver)](3-The-dyigo-Command-Driver.md), [4 Syntax: Scanner, AST and Parser](4-Syntax-Scanner-AST-and-Parser.md).

Sources:
- crates/gccheck/Cargo.toml
- crates/gccheck/src/lib.rs
- crates/gccheck/src/directives.rs
- crates/gccheck/src/decls.rs
- crates/gccheck/src/walk.rs
- crates/syntax/src/ast.rs
- crates/syntax/src/lib.rs
- crates/driver/src/main.rs
- crates/driver/src/embed.rs
- crates/lower/src/stat.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `1bcf467c9`</sub>
