# Syntax: Scanner, AST and Parser

<details>
<summary>Relevant source files</summary>

- [`crates/syntax/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/Cargo.toml)
- [`crates/syntax/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/src/lib.rs)
- [`crates/syntax/src/parser.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/src/parser.rs)
- [`crates/syntax/src/ast.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/src/ast.rs)
- [`crates/syntax/src/scanner.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/src/scanner.rs)
- [`crates/syntax/src/branches.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/src/branches.rs)
- [`crates/syntax/src/constraint.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/src/constraint.rs)
- [`crates/load/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/load/src/lib.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/main.rs)
- [`crates/load/src/tags.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/load/src/tags.rs)
- [`crates/load/src/cgo.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/load/src/cgo.rs)

</details>

The `dyigo-syntax` crate (`crates/syntax/Cargo.toml`, imported as `dyigo_syntax`) is the compiler's front end for Go source text. Its crate doc states the design contract in one line: "Scanner, AST and parser. Oracle: reference/go/src/cmd/compile/internal/syntax." Every module is a port of the corresponding file in Go's `cmd/compile/internal/syntax` package (plus `go/build/constraint` for `//go:build` lines), so that positions and error messages match `gc` byte for byte. The crate has no dependencies of its own and is depended on by almost every other crate in the workspace (`driver`, `load`, `types2`, `gccheck`, `tir`, `lower`, `emit`, `pgo`, `testdir`).

Control enters from the package loader: `crates/load/src/lib.rs:Loader::parse` registers each file's bytes in a shared `SourceMap`, then calls `dyigo_syntax::parse` to get an `ast::File` plus a `Vec<Error>`. Data leaves in three directions: the `File` trees go into the loaded `Package`s and on to the type checker (see [6 Type Checker (types2)](6-Type-Checker-types2.md)); syntax errors go into `Program::syntax_errors`; and the driver later runs `branches::check_branches` over every non-standard-library file before reporting errors through `SourceMap::position` (see [3 The dyigo Command (Driver)](3-The-dyigo-Command-Driver.md)).

## Components

- [4.1 Scanner and Source Positions](4-Syntax-Scanner-AST-and-Parser/4.1-Scanner-and-Source-Positions.md): `scanner.rs` tokenises Go source and queues lexical errors and directive comments as events; `lib.rs` defines `Pos`, `SourceMap` and `Position`; `line.rs` applies `//line` directives; `unicode.rs` and `hash.rs` supply Go-identical character classes and the fast hash maps used crate-wide.
- [4.2 Syntax Tree and Printer](4-Syntax-Scanner-AST-and-Parser/4.2-Syntax-Tree-and-Printer.md): `ast.rs` defines `Expr`/`ExprKind` (types are expressions), statements, declarations and the per-file root `File`; `printer.rs` renders expressions on one line for diagnostics, the way `syntax.String` does.
- [4.3 Parser and Branch Checks](4-Syntax-Scanner-AST-and-Parser/4.3-Parser-and-Branch-Checks.md): `parser.rs` is the recursive-descent parser with oracle-identical syntax errors and error recovery; `branches.rs` checks labels, `goto`, `break`, `continue` and `fallthrough` after parsing.
- `constraint.rs` (no child page of its own): a port of `go/build/constraint`. `parser.rs` uses `constraint::parse` to derive `File::go_version` from a `//go:build` line, and `crates/load/src/tags.rs` uses it to evaluate build tags (see [5 Package Loading](5-Package-Loading.md)).

## Subsystem diagram

```mermaid
flowchart TD
    LD["load/src/lib.rs Loader::parse"]
    SM["lib.rs SourceMap::add"]
    LN["line.rs line_bases"]
    PA["parser.rs parse"]
    SC["scanner.rs Scanner"]
    UC["unicode.rs"]
    CO["constraint.rs parse"]
    AST["ast.rs File / Expr"]
    ERR["Vec of lib.rs Error"]
    BR["branches.rs check_branches"]
    DRV["driver/src/main.rs"]
    T2["types2 Checker"]
    POS["lib.rs SourceMap::position"]
    PR["printer.rs expr_string"]

    LD -->|"file bytes"| SM
    SM --> LN
    SM -->|"base Pos"| LD
    LD -->|"src, base, next_id"| PA
    PA -->|"next() / events"| SC
    SC --> UC
    PA -->|"//go:build line"| CO
    PA --> AST
    PA --> ERR
    AST --> DRV
    DRV --> BR
    BR --> PR
    BR --> ERR
    AST --> T2
    ERR -->|"pos"| POS
```

## Data flow

1. **Register the file.** `crates/load/src/lib.rs:Loader::parse` calls `SourceMap::add(name, src)` (`crates/syntax/src/lib.rs:SourceMap::add`). `add` records the line starts, collects `//line` bases via `line::line_bases`, assigns the file a disjoint range of global positions starting at `next` (the first file gets base 1, since 0 means "no position"), and returns the base.
2. **Parse.** The loader calls `crates/syntax/src/parser.rs:parse(src, base, &mut self.next_id)`. `parse` builds a `Parser` around `Scanner::new(src, base, Comments::Directives)`, runs `Parser::file`, and then fills in the `File` fields collected on the side: `go_version`, `directives`, `pragmas`, `check_errors` and `broken_bodies`. It returns `(File, Vec<Error>)`. The loader appends the errors to `Program::syntax_errors`. `parse_file` is a variant that returns the first error as `Err`.
3. **Scan on demand.** The parser pulls one token at a time from `Scanner` and drains its `Event`s (`Event::Error`, `Event::Comment`) after each call, turning scanner errors into parse errors and comments into directives and pragmas.
4. **Branch checks.** After loading, `crates/driver/src/main.rs` calls `dyigo_syntax::branches::check_branches(f, &map.borrow())` for every file of every package that is not `in_std`. The type checker is created with `Config { ignore_branch_errors: true, .. }` so these errors are reported once, as gc does it from its parser.
5. **Report.** If any collected error starts with `"syntax error"`, the driver reports and stops before type checking. Each `Error::pos` is resolved with `SourceMap::position`, which applies `//line` directives. `SourceMap::absolute_position` ignores them. Expressions quoted in messages go through `SourceMap::expr_string` → `printer::expr_string`, which gets literal text back from the source through `parser::literal_text`.

```mermaid
sequenceDiagram
    participant LD as "load Loader::parse"
    participant SM as "SourceMap"
    participant P as "parser::parse"
    participant SC as "Scanner"
    participant DR as "driver main.rs"
    participant BR as "branches::check_branches"
    LD->>SM: add(name, src)
    SM-->>LD: base Pos
    LD->>P: parse(src, base, next_id)
    P->>SC: next() repeatedly
    SC-->>P: tokens and events
    P-->>LD: (File, Vec of Error)
    DR->>BR: check_branches(file, map)
    BR-->>DR: Vec of Error
    DR->>SM: position(err.pos)
    SM-->>DR: Position file:line:col
```

## Shared data types

These are the types that cross component boundaries. Full field-by-field treatment of the tree is on [4.2 Syntax Tree and Printer](4-Syntax-Scanner-AST-and-Parser/4.2-Syntax-Tree-and-Printer.md), and of the scanner types on [4.1 Scanner and Source Positions](4-Syntax-Scanner-AST-and-Parser/4.1-Scanner-and-Source-Positions.md).

`crates/syntax/src/lib.rs:Pos` and `crates/syntax/src/lib.rs:Error`:

```rust
/// A byte offset into the concatenation of all files of a `SourceMap`. 0 is no position.
pub type Pos = u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub pos: Pos,
    pub msg: String,
}
```

A `Pos` is global, not per file: every tree node and every error carries only this `u32`, and only `SourceMap` can turn it into text. `Error` is the single error currency of the scanner, parser and branch checker (and of the loader and driver downstream). `msg` holds the gc-identical message, without the position prefix.

`crates/syntax/src/lib.rs:SourceMap`, `SourceFile` and `Position`:

```rust
struct SourceFile {
    name: String,
    src: Vec<u8>,
    base: Pos,
    line_starts: Vec<u32>,
    /// Bases set by line directives, in source order.
    line_bases: Vec<line::LineBase>,
}

pub struct SourceMap {
    files: Vec<SourceFile>,
    next: Pos,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub file: String,
    /// 0 if the position is unknown.
    pub line: usize,
    /// In bytes from 1; 0 after a line directive without a column.
    pub col: usize,
}
```

`SourceMap::default()` starts `next` at 1. `add` advances `next` by `src.len() + 1`, so files occupy disjoint, increasing ranges and `find` locates a file with a binary search on `base` (`partition_point`). `SourceFile` keeps a copy of `src` so that `token_text` and `literal` can rescan the source later. `Position`'s `Display` prints `file:line:col`, `file:line` when `col` is 0, or `<unknown position>`.

`crates/syntax/src/ast.rs:Expr` (line 44) and `ExprId`:

```rust
pub type ExprId = u32;

pub struct Expr {
    pub id: ExprId,
    /// As in the oracle for binary expressions (the operator), slice expressions (`[`)
    /// and function types (the parameters); otherwise the start.
    pub pos: Pos,
    /// The position gc gives to the operation: that of the dot, bracket or parenthesis
    /// after the operand of primary expressions, otherwise `pos`.
    pub op: Pos,
    /// Position of the last token, e.g. the closing parenthesis of a call.
    pub end: Pos,
    pub kind: ExprKind,
}
```

`id` comes from the `next_id` counter that the caller passes to `parse`. The loader keeps one counter for the whole program, so ids are unique across files and later phases can key side tables by `ExprId`.

`crates/syntax/src/ast.rs:File` (line 261):

```rust
pub struct File {
    pub pos: Pos,
    /// The name is empty if the package clause has errors; the file is then empty.
    pub package: Ident,
    pub imports: Vec<Import>,
    /// The position of the path of each import.
    pub import_paths: Vec<Pos>,
    pub decls: Vec<Decl>,
    pub directives: Vec<Directive>,
    pub pragmas: Vec<Pragma>,
    /// Minimum version implied by a `//go:build` line before the package clause,
    /// e.g. "go1.22", or empty.
    pub go_version: String,
    pub eof: Pos,
    /// Errors that the oracle's type checker reports about constructs this tree
    /// cannot express: struct tags that are not strings.
    pub check_errors: Vec<crate::Error>,
    /// The positions of function bodies with syntax errors, whose labels and
    /// branches are not checked.
    pub broken_bodies: Vec<Pos>,
}
```

`parse` sets `pos` to the file's base and `eof` to `base + src.len()`. The last two fields are side channels between components: `check_errors` is handed to the type checker so it can report those errors at the oracle's stage, and `broken_bodies` tells `check_branches` which function bodies to skip.

## Key design decisions

- **Oracle fidelity over idiom.** Module layout, error wording, error positions (the three positions on `Expr`) and even Unicode tables follow Go's `cmd/compile/internal/syntax`, so that dyigo's diagnostics match `gc`'s. The test runner in [15 Official Test Runner (dyigo-testdir)](15-Official-Test-Runner-dyigo-testdir.md) works against Go's official test suite.
- **No failure, only errors.** The scanner, parser and branch checker never stop on bad input. They return `Vec<Error>` and keep going, using `ExprKind::Bad` placeholders and resynchronisation. The driver decides when to stop: only errors starting with `"syntax error"` prevent type checking.
- **One global position space.** A compact `u32` `Pos` across all files keeps tree nodes small. All file, line and column work, including `//line` handling, happens on demand in `SourceMap`.
- **Branch checks belong to syntax.** As in gc, label and branch errors come from the syntax package, so types2 is configured with `ignore_branch_errors: true`. Standard-library packages are not branch-checked.
- **Caller-owned id counter.** `parse` takes `next_id: &mut ExprId` rather than owning a counter, so one counter spans every file of a program. Throwaway parses such as `crates/load/src/cgo.rs` pass `&mut 0`.

Sources:
- crates/syntax/Cargo.toml
- crates/syntax/src/lib.rs
- crates/syntax/src/parser.rs
- crates/syntax/src/ast.rs
- crates/syntax/src/scanner.rs
- crates/syntax/src/branches.rs
- crates/syntax/src/constraint.rs
- crates/load/src/lib.rs
- crates/driver/src/main.rs
- crates/load/src/tags.rs
- crates/load/src/cgo.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
