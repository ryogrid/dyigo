# Syntax Frontend
<details>
<summary>Relevant source files</summary>

- [`crates/syntax/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/syntax/src/lib.rs)
- [`design/02-frontend.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/02-frontend.md)

</details>

The syntax frontend is the `dyigo-syntax` crate (`crates/syntax`), a port of Go's `cmd/compile/internal/syntax` package: a scanner with automatic semicolon insertion, a recursive-descent parser producing an AST, `//go:` directives kept attached to their declarations, and `//line` directive support. It is the first stage that touches source text — the loader ([Package Loading](3-Package-Loading.md)) hands it file bytes plus a base position, and it returns a `File` AST and a list of errors; it never fails hard, because both scanner and parser recover and keep going so that one bad file does not hide errors in others. Error message text follows the oracle (the reference Go compiler) because the test suites match on it. Everything downstream — the [type checker](5-Type-Checker-types2-Port.md), lowering, and code generation — consumes the AST and the `SourceMap` that this crate maintains for turning positions back into `file:line:col` text.

## Components

- [4.1 Scanner and Source Positions](4-Syntax-Frontend/4.1-Scanner-and-Source-Positions.md) — tokenization, literal validation, comment/directive events, Unicode character classes, and `//line` handling.
- [4.2 AST and Parser](4-Syntax-Frontend/4.2-AST-and-Parser.md) — the node types, stable expression ids, and the recursive-descent parser with error recovery.
- [4.3 Printer, Hashing and Build Constraints](4-Syntax-Frontend/4.3-Printer-Hashing-and-Build-Constraints.md) — printing expressions for diagnostics, the hash map used across the compiler, branch/label checking, and build-constraint expressions.

The crate root (`crates/syntax/src/lib.rs`) declares the modules `ast`, `branches`, `constraint`, `hash`, `line`, `parser`, `printer`, `scanner`, and `unicode`, re-exports `parser::parse` as the main entry point, and defines the shared vocabulary: `Pos`, `Error`, `Position`, and `SourceMap`.

## Subsystem diagram

```mermaid
flowchart TD
    Loader["crates/load Loader::parse"] --> SM["SourceMap::add registers file bytes"]
    SM --> Parse["parser::parse src, base, next_id"]
    Parse --> Scanner["scanner::Scanner tokens and events"]
    Scanner --> Unicode["unicode character classes"]
    Parse --> AST["ast::File with stable ExprId nodes"]
    Scanner --> Line["line::line_bases from line directives"]
    Line --> SM
    AST --> Checker["crates/types2 checker"]
    SM --> Checker
    AST --> Printer["printer::expr_string for messages"]
    Constraint["constraint::parse build expressions"] --> Loader
    Branches["branches label and goto checks"] --> Checker
```

## Data flow

1. The loader registers each file with `SourceMap::add(name, src)` (`crates/syntax/src/lib.rs:SourceMap::add`), which stores a copy of the bytes, precomputes line-start offsets, scans for `//line` directives via `line::line_bases`, and returns the `Pos` of the file's first byte. Positions are `u32` offsets into the concatenation of all registered files, with `0` reserved as "no position"; registration panics if total source exceeds 4 GiB.
2. The loader calls `parse(src, base, &mut next_id)` (`crates/syntax/src/lib.rs:parse`, re-exported from `parser`). The parser drives the scanner token by token; scanner errors and comment events arrive interleaved with tokens, and `//go:` directives are attached to the declarations they precede.
3. The result is an `ast::File` whose expression nodes carry stable ids drawn from the shared `next_id` counter, plus a `Vec<Error>`. Per the design, nodes are not mutated by later stages: the checker records facts (types, modes, constant values, selections, instantiations) in tables indexed by expression id.
4. Diagnostics anywhere in the compiler resolve a `Pos` through `SourceMap::position`, which applies `//line` directives, or `absolute_position`, which ignores them. `SourceMap::token_text` re-scans at a position to recover a token's text, and `expr_string` prints an expression the way the oracle's `syntax.String` does, recovering literal text from the stored source bytes.

## Shared data types

`crates/syntax/src/lib.rs:Pos` and `Error` — the position and diagnostic currency of the whole compiler.

```rust
/// A byte offset into the concatenation of all files of a `SourceMap`. 0 is no position.
pub type Pos = u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub pos: Pos,
    pub msg: String,
}
```

Because every file shares one offset space, a `Pos` alone identifies a byte in some file; AST nodes store only `Pos` values, never file references. `pos: 0` marks errors with no meaningful location (for example, a package that could not be found).

`crates/syntax/src/lib.rs:Position` — the human-readable form produced by the `SourceMap`.

```rust
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub file: String,
    /// 0 if the position is unknown.
    pub line: usize,
    /// In bytes from 1; 0 after a line directive without a column.
    pub col: usize,
}
```

Its `Display` impl prints `<unknown position>`, just the file, `file:line`, or `file:line:col` depending on which fields are zero. Columns are byte offsets from 1, not rune counts, matching gc.

`crates/syntax/src/lib.rs:SourceMap` — the registry that makes positions resolvable.

```rust
pub struct SourceMap {
    files: Vec<SourceFile>,
    next: Pos,
}
```

Each private `SourceFile` keeps the file name, a copy of the source bytes, its base `Pos`, the line-start table, and the `LineBase` list from line directives. Lookup is a binary search over bases (`partition_point`), then a binary search over line starts; applying a line directive adjusts file, line, and column relative to where the directive took effect, with a directive without a column forcing column `0` for the rest of its span. The loader owns the `SourceMap` in an `Rc<RefCell<...>>` and shares it with the checker, so files parsed later (including generated ones such as `_testmain.go` and cgo output) join the same offset space.

## Key design decisions

- **Port, do not reinvent.** Scanner, parser, AST shape, directive handling, and error texts track `cmd/compile/internal/syntax` so the two can be read side by side and updated together, and so oracle test expectations keep matching. The same file-by-file discipline applies to the checker in `crates/types2`.
- **Stable ids instead of mutation.** Expression nodes have ids from one program-wide counter; the checker and later stages key their facts by id rather than annotating the tree. This is what lets the loader leak ASTs as `&'static File` and share them freely.
- **Never fail.** The scanner queues errors as events and continues; the parser recovers. A `parse` call always returns a `File`, possibly partial, plus errors — callers decide when accumulated errors abort the build.
- **Language-version gating starts here.** Features are gated on the version from `go.mod` or `//go:build` as in the oracle's `version.go`, including per-iteration loop variables (1.22), `new(expr)` (1.26), and the 1.27 additions: generic methods (which never satisfy interface methods), promoted fields as struct-literal keys, and extended assignability of generic function values. The frontend records what it needs for these checks; enforcement is split between the checker, `crates/gccheck`, `branches.rs` (labels and branches), and the driver.
- **Build constraints live in this crate** (`constraint.rs`, a port of `go/build/constraint`) even though file selection is the loader's job, because the same expression type also yields the minimum Go version a file implies, which the frontend needs.

Sources:
- `crates/syntax/src/lib.rs`
- `design/02-frontend.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
