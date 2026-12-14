# Package Loading
<details>
<summary>Relevant source files</summary>

- [`crates/load/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/load/src/lib.rs)
- [`design/06-stdlib.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/06-stdlib.md)

</details>

Package loading (`crates/load`, oracle `go/build` and
`cmd/go/internal/load`, as far as needed to compile programs whose modules
are on this computer) turns a request — a list of `.go` files, a directory,
import paths, or a package under test — into a `Program`: every package the
program imports, parsed, in import order (each package after those it
imports), plus the syntax and import errors found on the way. The driver
configures a `Loader` (goroot, overlay, build tags, main module, cgo) and
hands the resulting `Program` to the type checker; nothing downstream reads
the filesystem for Go source again. Packages that import `"C"` are
processed by the official cgo tool during loading, so the checker only ever
sees generated Go files plus a `cgo::Build` describing the C side.

The standard library is not special-cased as precompiled data: it is loaded
from the official Go sources under the goroot, unmodified where possible,
with dyigo's adaptations supplied by an overlay directory of replacement
files at the same relative paths (`design/06-stdlib.md`). The same loader
therefore handles user code, module dependencies from the local module
cache, vendored standard-library packages, and the overlay.

## Components

- [3.1 Loader and Package Patterns](3-Package-Loading/3.1-Loader-and-Package-Patterns.md) — the `Loader` entry points, import resolution order, cycle detection, and expanding `dyigo test` package patterns.
- [3.2 Modules and Build Constraints](3-Package-Loading/3.2-Modules-and-Build-Constraints.md) — `go.mod` parsing, module-cache dependencies, build tags and file-name/header constraint matching.
- [3.3 The Standard Library Overlay](3-Package-Loading/3.3-The-Standard-Library-Overlay.md) — the overlay `MANIFEST` rules and how replacement files remove and add declarations.
- [3.4 Loading Test Variants of Packages](3-Package-Loading/3.4-Loading-Test-Variants-of-Packages.md) — own and external test files, the synthetic test main package, and `-X`-style string setting.

## Subsystem diagram

```mermaid
flowchart TD
    DRV["driver: loader configuration"] --> LOADER["Loader in crates/load/src/lib.rs"]
    REQ["files, directory, import paths, test package"] --> LOADER
    LOADER --> FIND["find: extra, module, std, dependency"]
    FIND --> PARSE["parse_package: list files, apply tags"]
    PARSE --> OVERLAY["overlay rules and replacement files"]
    PARSE --> CGO["cgo.rs: run official cgo tool"]
    PARSE --> SYN["dyigo-syntax parse, SourceMap"]
    SYN --> VISIT["visit_parsed: recurse into imports"]
    VISIT --> FIND
    VISIT --> PROG["Program: packages in import order"]
    PROG --> CHECK["driver check loop, types2"]
    MOD["modules.rs: go.mod and dependencies"] --> LOADER
    TAGS["tags.rs: build constraints"] --> PARSE
    TEST["test.rs: test variants and test main"] --> LOADER
```

## Data flow

1. The driver builds a `Loader` with `Loader::new(goroot)`, then sets the
   overlay (`Loader::set_overlay`, which reads the overlay `MANIFEST`
   rules), the main module (`Loader::set_module`, which parses `go.mod` and
   resolves its dependencies), build tags, the cgo tool, and any `-I`
   `extra` package sources.
2. One of the entry points creates root packages: `load_files` (path
   `command-line-arguments`), `load_dir` (module path if inside the main
   module, else `command-line-arguments`), `load_paths` (resolve each import
   path first), or the test loader in `test.rs`.
3. `Loader::visit` parses a package (`parse_package`) and
   `visit_parsed` then recurses into its imports in path order, skipping
   `unsafe`; a package is appended to `Program::packages` only after all
   its imports, and re-entering a package still on the import stack is
   reported as an import cycle with the chain spelled out.
4. Import resolution (`find`) tries, in order: relative-path rewriting
   against `local_prefix` or the importing package, `extra` sources,
   vendored packages for std importers (`vendor/…`, or `cmd/vendor/…` under
   `cmd/`), the main module, the standard library (only for paths whose
   first element has no dot, and only if the directory exists in the goroot
   or the overlay), and finally module dependencies. Failures produce
   gc-style messages such as "no required module provides package …" or
   "… is not in …; try: go mod download".
5. `parse_package` lists the directory with the overlay applied (`list`
   merges overlay files over the original directory by name), filters by
   build constraints on file name and header, applies overlay rules
   (allowed-file lists, `noarch`, cgo permission, generated string files),
   checks that all files declare the same package, separates cgo files,
   and parses the rest with `dyigo_syntax::parse` into the shared
   `SourceMap`. Overlay files have their declarations removed from the
   originals they replace (`Part::files`).
6. If the package imports `"C"`, `run_cgo` runs the cgo tool and adds the
   generated Go files; foreign-language sources without cgo are an error,
   while prebuilt `.syso` objects become a `cgo::Build` directly.
7. The finished `Program` — packages with resolved `imports` maps
   (written path to denoted path, without `unsafe` and failed imports),
   `syntax_errors`, and `import_errors` positioned at the import path or 0
   for requested packages — goes back to the driver for checking.

## Shared data types

`crates/load/src/lib.rs:Package`

```rust
pub struct Package {
    /// "command-line-arguments" for a file list, "vendor/golang.org/x/..." for
    /// packages vendored by the standard library.
    pub path: String,
    pub dir: PathBuf,
    pub name: String,
    pub files: Vec<&'static File>,
    pub file_names: Vec<PathBuf>,
    /// Assembly files permitted by build tags (directories only).
    pub asm_files: Vec<PathBuf>,
    /// If the package imports "C".
    pub cgo: Option<cgo::Build>,
    /// E.g. "go1.27"; empty permits everything. Files may have their own version.
    pub go_version: String,
    pub in_std: bool,
    /// Import paths as written, and the paths of the packages they denote. Without
    /// "unsafe" and imports that failed.
    pub imports: BTreeMap<String, String>,
}
```

`files` holds leaked syntax trees (`&'static File`): the checker keeps
references into them, and the driver frees the boxes after lowering.
`file_names` is parallel to `files`. `asm_files` collects `.s` files the
build tags permit — dyigo has no Plan 9 assembler, so they are recorded
(and handed to cgo when present) rather than assembled. `in_std` drives
several downstream distinctions: overlay rules, cgo permission, which files
get directive checks, and error suppression. `imports` is filled in by
`visit_parsed` after recursion, mapping each written import path to the
resolved package path (they differ for vendored and relative imports).

`crates/load/src/lib.rs:Program`

```rust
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

The ordering invariant — imports before importers — is what lets the driver
type-check in a single forward pass. Errors are accumulated rather than
returned, so one load reports every missing package and syntax error;
`Program::package(path)` looks a package up by path (the driver uses it to
decide whether `runtime` must be spliced in).

`crates/load/src/lib.rs:Loader`

```rust
pub struct Loader {
    goroot: PathBuf,
    pub tags: Tags,
    /// For packages that import "C". Those of the standard library do so only if a rule of the
    /// overlay says it; all others have the tag "cgo".
    pub cgo: Option<cgo::Cgo>,
    /// See `overlay.rs`.
    overlay: Option<PathBuf>,
    rules: overlay::Rules,
    pub module: Option<Module>,
    /// The modules it requires.
    dependencies: Vec<Module>,
    /// Version of packages that belong neither to a module nor to the standard library.
    pub go_version: String,
    /// Packages at given import paths, which take precedence over all others.
    pub extra: HashMap<String, Source>,
    /// What `./x` is relative to when imported by files outside a module, like the
    /// flag -D of the oracle's compiler: with "test" it denotes test/x.
    pub local_prefix: Option<String>,
    /// Packages, variables and the values they get, like the flag -X of the oracle's linker.
    pub set_strings: Vec<(String, String, String)>,
    /// For `Checker::new`.
    pub source_map: Rc<RefCell<SourceMap>>,
    pub next_id: ExprId,
}
```

A `Loader` is configured once and used for one program (the test command
builds a second one just to expand patterns). `source_map` is shared with
the checker so positions from parsing stay meaningful through checking and
lowering; `next_id` is the syntax frontend's expression-id counter, shared
so ids stay unique across all files of the program, including generated
ones. `set_strings` implements linker-style `-X` variable setting at load
time by rewriting the variable's initialiser in the syntax tree.

`crates/load/src/lib.rs:Source` and `crates/load/src/lib.rs:Module`

```rust
/// Where the files of a package are.
#[derive(Clone, Debug)]
pub enum Source {
    /// The files that build tags permit, without tests.
    Dir(PathBuf),
    /// Exactly these files.
    Files(Vec<PathBuf>),
}

/// A module that provides packages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub path: String,
    pub dir: PathBuf,
    /// E.g. "go1.21"; "go1.16" if the file has no go line.
    pub go_version: String,
}
```

`Source` distinguishes a directory package (file selection by build tags)
from an explicit file list (the command-line files, or a `-I path=a.go,b.go`
mapping). `Module` is the main module or one required dependency, with the
directory its packages live in and the language version its `go.mod`
declares, which becomes the `go_version` of every package it provides.

## Key design decisions

- **Compile the official standard library (D3).** The loader reads
  `reference/go/src` directly; adaptations live in `overlay/` at the same
  relative paths and the submodule is never edited. Replacements range from
  whole packages (`testing/internal/testdeps` without fuzzing/coverage) to
  selected files (`runtime`: the allocator and collector from the oracle,
  the rest implemented by calls into the Rust runtime), to disabling
  assembly (`math`, `crypto/*`, `math/big` via the `purego` /
  `math_big_pure_go` tags the driver sets). Because there is no Plan 9
  assembler, packages that select assembly by `GOARCH` only get generic
  variants from the overlay.
- **Missing runtime functions are named build errors.** The library reaches
  the runtime through `//go:linkname` and body-less declarations; lowering
  resolves them against the program's Go definitions, emitter intrinsics
  and the runtime's `rt_*` functions, and a reachable function without an
  implementation fails the build naming it — so no list of stubs has to be
  maintained (`design/06-stdlib.md`).
- **Modules are read, not managed.** The loader parses the main module's
  `go.mod` and finds dependencies in the local module cache; it never
  downloads. A required module absent from the cache produces the
  "try: go mod download" error, deferring module management to the real
  `go` tool (and, eventually, to a dyigo-compiled `cmd/go` driving dyigo).
- **One pass, accumulated errors.** Loading never stops at the first
  problem: missing packages, cycles and syntax errors are collected with
  positions, and the driver decides which classes abort before type
  checking. The exception is a package that cannot be parsed as a unit at
  all (mixed package names, no Go files, build constraints excluding
  everything), which fails its root or import with a single message.
- **cgo is a loading step.** Because cgo generates Go source, it runs
  inside `parse_package`; std packages may import `"C"` only where an
  overlay rule allows it, all other packages get the `cgo` build tag when
  the tool is configured. Syntax errors suppress the cgo run so the better
  positioned parser errors are reported instead.
- **Determinism:** directory listings, import traversal and overlay merges
  all go through `BTreeMap`/`BTreeSet`, so package and file order do not
  depend on filesystem iteration order.

Sources:
- `crates/load/src/lib.rs`
- `design/06-stdlib.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
