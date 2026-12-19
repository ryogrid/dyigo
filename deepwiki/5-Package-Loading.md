# Package Loading

<details>
<summary>Relevant source files</summary>

- [`crates/load/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/load/Cargo.toml)
- [`crates/load/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/load/src/lib.rs)
- [`crates/load/src/overlay.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/load/src/overlay.rs)
- [`crates/load/src/test.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/load/src/test.rs)
- [`crates/load/src/patterns.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/load/src/patterns.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)
- [`crates/driver/src/goasm.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/goasm.rs)

</details>

The `dyigo-load` crate (`crates/load`) finds and parses the packages of a Go program together with everything they import. Its module comment names its oracles: `go/build/build.go` and `cmd/go/internal/load`, implemented "as far as needed to compile programs whose modules are on this computer". It depends only on `dyigo-syntax` (the parser, `SourceMap`, AST) and `dyigo-regex` (`crates/load/Cargo.toml`). Packages that import `"C"` are handed to the external cgo tool before their generated Go files are parsed.

Control enters from the driver: `crates/driver/src/main.rs:loader` builds a configured `Loader` (GOROOT, overlay, build tags, cgo tool, main module), and `crates/driver/src/main.rs:check` calls one of `load_test`, `load_dir`, `load_paths` or `load_files`. What leaves is a `Program`: parsed packages in dependency order (each after the packages it imports), plus syntax errors and import errors. The driver then feeds each `Package` to the `dyigo_types2::Checker` (see [6 Type Checker (types2)](6-Type-Checker-types2.md)) and takes the cgo `Build`s for linking.

## Components

- [5.1 Loader and Package Discovery](5-Package-Loading/5.1-Loader-and-Package-Discovery.md) — the `Loader`, its depth-first import walk (`visit`/`import`/`find`), import-path resolution, overlay-aware directory listing, command-line patterns (`patterns.rs`) and test programs (`test.rs`).
- [5.2 Modules, Vendoring and the Module Cache](5-Package-Loading/5.2-Modules-Vendoring-and-the-Module-Cache.md) — `go.mod` parsing, the list of required modules found in the vendor directory or the module cache, and standard-library vendoring (`modules.rs`).
- [5.3 Build Tags and File Selection](5-Package-Loading/5.3-Build-Tags-and-File-Selection.md) — the `Tags` set, file-name and `//go:build` header matching, and which files of a directory form the package (`tags.rs`).
- [5.4 cgo Package Processing](5-Package-Loading/5.4-cgo-Package-Processing.md) — running the cgo tool on files that import `"C"`, `#cgo` flags, foreign sources and `.syso` objects (`cgo.rs`).

## Subsystem diagram

```mermaid
flowchart TD
    DRV["driver main.rs: loader() and check()"]
    PAT["patterns.rs: Loader::packages"]
    TST["test.rs: Loader::load_test"]
    LIB["lib.rs: load_files / load_dir / load_paths"]
    WALK["lib.rs: visit, visit_parsed, import"]
    FIND["lib.rs: Loader::find"]
    MOD["modules.rs: GoMod, dependencies"]
    LIST["lib.rs: Loader::list"]
    OVL["overlay.rs: Rules, Declared"]
    PP["lib.rs: Loader::parse_package"]
    TAGS["tags.rs: Tags::match_name, match_header"]
    SYN["dyigo_syntax::parse"]
    CGO["cgo.rs: Cgo::run"]
    PROG["Program: packages, errors"]
    CHK["dyigo_types2::Checker"]

    DRV --> LIB
    DRV --> TST
    DRV -.->|"driver test.rs expands patterns"| PAT
    DRV -->|"set_module"| MOD
    DRV -->|"set_overlay"| OVL
    TST --> WALK
    LIB --> WALK
    WALK --> FIND
    FIND --> MOD
    WALK --> PP
    PP --> LIST
    LIST --> OVL
    PP --> TAGS
    PP --> SYN
    PP -->|"files importing C"| CGO
    CGO -->|"generated .go files"| SYN
    WALK --> PROG
    PROG --> CHK
```

## Data flow

1. **Configuration.** `crates/driver/src/main.rs:loader` calls `Loader::new(goroot())`, sets `go_version` and `local_prefix = "test"`, calls `Loader::set_overlay` (which reads the overlay's `MANIFEST` into `overlay::Rules`), turns on tags such as `purego` and `math_big_pure_go`, installs a `cgo::Cgo` unless `CGO_ENABLED=0`, copies extra packages into `Loader::extra`, and calls `Loader::set_module` for the nearest directory with a `go.mod` (`crates/load/src/lib.rs:Loader::set_module` parses it with `modules::GoMod::parse` and computes `dependencies`).
2. **Roots.** `load_files` makes one `Found` with path `command-line-arguments` and `Source::Files`; `load_dir` derives the import path from the main module when the directory lies inside it; `load_paths` resolves each path with `find`; `test.rs:Loader::load_test` parses the package under test with its test files and synthesizes a `_testmain.go` main package (`crates/load/src/lib.rs:Loader::load_dir`, `crates/load/src/test.rs:Loader::load_test`).
3. **Walk.** `crates/load/src/lib.rs:Loader::load` visits each root. `visit` parses the package, then `visit_parsed` collects all import paths of its files in sorted order ("as go list does"), skips `unsafe`, and calls `import` for each before pushing the package itself — so `Program::packages` is in dependency order.
4. **Resolution.** `crates/load/src/lib.rs:Loader::find` tries, in order: relative paths (joined onto `local_prefix` or the importing package), `Loader::extra`, a rejection of `"C"` when cgo is off, the standard library's `vendor/` or `cmd/vendor/` for importers in std, the main module, the standard library (or overlay) for paths whose first element has no dot, and finally a required module via `Loader::dependency`.
5. **Cycle detection.** `Loader::import` marks packages in `State::done` as `false` while loading and `true` when finished; meeting a `false` entry produces `import cycle not allowed: ...` built from `State::stack`.
6. **Parsing a package.** `crates/load/src/lib.rs:Loader::parse_package` lists the directory through `Loader::list` (which substitutes the overlay's directory when one exists), applies the package's overlay `Rule` and build tags to each file, parses kept Go files with `Loader::parse` into the shared `SourceMap`, merges overlay files over originals with `Part::files`, and sets aside files that import `"C"`.
7. **cgo.** `crates/load/src/lib.rs:Loader::run_cgo` passes those files to `cgo::Cgo::run`, parses the Go files it generates, and stores the resulting `cgo::Build` in `Package::cgo`; with no cgo files, C/C++ sources are an error and `.syso` objects still produce a `Build`.
8. **Hand-off.** `crates/driver/src/main.rs:check` prepends `runtime` (loaded separately with `load_paths`) when building, reports `import_errors` at position 0 (packages asked for that are missing), and checks each package with `c.import_map = p.imports` and `c.conf.go_version = p.go_version`.

```mermaid
sequenceDiagram
    participant D as "driver check()"
    participant L as "Loader"
    participant F as "Loader::find"
    participant P as "parse_package"
    participant C as "cgo::Cgo"
    D->>L: "load_dir(dir)"
    L->>P: "parse root package"
    P-->>L: "Package with files"
    L->>F: "import path"
    F-->>L: "Found (path, Source, go_version)"
    L->>P: "parse imported package"
    P->>C: "run(files importing C)"
    C-->>P: "generated files and Build"
    P-->>L: "Package"
    L-->>D: "Program in dependency order"
```

## Shared data types

```rust
// crates/load/src/lib.rs:Module (line 25)
pub struct Module {
    pub path: String,
    pub dir: PathBuf,
    /// E.g. "go1.21"; "go1.16" if the file has no go line.
    pub go_version: String,
}
```

A module's path, its directory on disk (main module root, vendor directory or module cache), and its language version, which becomes the `go_version` of every package it provides.

```rust
// crates/load/src/lib.rs:Source (line 34)
pub enum Source {
    /// The files that build tags permit, without tests.
    Dir(PathBuf),
    /// Exactly these files.
    Files(Vec<PathBuf>),
}
```

`Dir` triggers tag-based file selection and the overlay; `Files` takes the list as given (only the `cgo` tag is set). `Loader::extra` maps import paths to a `Source` and overrides all other resolution.

```rust
// crates/load/src/lib.rs:Package (line 41)
pub struct Package {
    pub path: String,
    pub dir: PathBuf,
    pub name: String,
    pub files: Vec<&'static File>,
    pub file_names: Vec<PathBuf>,
    pub asm_files: Vec<PathBuf>,
    pub cgo: Option<cgo::Build>,
    pub go_version: String,
    pub in_std: bool,
    pub std_asm: bool,
    pub imports: BTreeMap<String, String>,
}
```

(Doc comments omitted.) `files` and `file_names` are parallel; files are leaked boxes (`Loader::add_file`) because the checker keeps references into the tree, and the driver's `free_front_end` frees them. `name` is the package clause of the first file added. `imports` maps each import path as written to the resolved package path (they differ for vendored or relative imports) and excludes `unsafe` and failed imports. `in_std` selects overlay rules and std vendoring. `std_asm` marks a standard-library package that keeps its assembly because its overlay `MANIFEST` rule says `asm` (`crates/load/src/lib.rs:Loader::parse_package`); the driver's `crates/driver/src/goasm.rs` assembles such packages alongside non-std ones.

```rust
// crates/load/src/lib.rs:Program (line 64)
#[derive(Default)]
pub struct Program {
    /// Every package comes after those it imports.
    pub packages: Vec<Package>,
    pub syntax_errors: Vec<Error>,
    /// Packages that cannot be found or loaded, and import cycles; at the position of the
    /// import path, or 0 for the packages asked for.
    pub import_errors: Vec<Error>,
}
```

The output of every load call. The ordering invariant lets the driver type-check packages front to back.

```rust
// crates/load/src/lib.rs:Found (line 106)
struct Found {
    path: String,
    source: Source,
    go_version: String,
    in_std: bool,
}
```

The private result of `find`: a resolved but unparsed package. Standard-library packages get `go_version` `go1.{RELEASE}` and `in_std: true`.

The `Loader` itself (fields `goroot`, `tags`, `cgo`, `overlay`, `rules`, `module`, `dependencies`, `extra`, `local_prefix`, `set_strings`, `source_map`, `next_id`) and the walk state `State` are quoted and explained in [5.1 Loader and Package Discovery](5-Package-Loading/5.1-Loader-and-Package-Discovery.md).

## Key design decisions

- **Local modules only.** Resolution never downloads; a required module missing from the cache yields `module ... is not in ...; try: go mod download` (`crates/load/src/lib.rs:Loader::find`).
- **The overlay replaces, not adds.** `Loader::list` reads the overlay directory instead of the original when it exists, and `Part::files` removes from original files the names that overlay files declare (`overlay::Declared`). Per-package `MANIFEST` rules (`noarch`, `cgo`, `asm`, `string`, `only`) further shape selection; see [14 Standard Library Overlay](14-Standard-Library-Overlay.md).
- **Assembly policy.** Packages outside std that the overlay does not adapt, and std packages whose overlay rule is `asm` (`overlay::Rule::asm`, recorded as `Package::std_asm`), get `purego` and `noasm` turned off, so their assembly is used, unless `DYIGO_PUREGO` is set ([`crates/load/src/lib.rs:Loader::parse_package`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/load/src/lib.rs)).
- **One shared `SourceMap` and expression-id counter** (`Loader::source_map`, `Loader::next_id`) across all files, so positions and `ExprId`s are unique program-wide for the checker.
- **Errors are collected, not fatal.** Missing packages and cycles go to `Program::import_errors` at the import's position; the driver decides which to report (see [3 The dyigo Command (Driver)](3-The-dyigo-Command-Driver.md)).
- **Variable injection like `-X`.** `Loader::set_strings` rewrites string variables at parse time via `test::set_string`; `load_test` uses it to set `testing.testBinary`.

Sources:
- crates/load/Cargo.toml
- crates/load/src/lib.rs
- crates/load/src/overlay.rs
- crates/load/src/test.rs
- crates/load/src/patterns.rs
- crates/driver/src/main.rs
- crates/driver/src/goasm.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
