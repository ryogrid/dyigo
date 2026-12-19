# The dyigo Command (Driver)

<details>
<summary>Relevant source files</summary>

- [`Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/Cargo.toml)
- [`crates/driver/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/Cargo.toml)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)
- [`crates/driver/src/test.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/test.rs)
- [`crates/driver/src/embed.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/embed.rs)
- [`crates/driver/src/goasm.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/goasm.rs)
- [`crates/driver/src/pool.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/src/pool.rs)
- [`crates/lower/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/src/lib.rs)
- [`crates/emit/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/lib.rs)
- [`crates/emit/src/units.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/emit/src/units.rs)

</details>

The `dyigo` binary is built from the `crates/driver` crate (package name `dyigo` in `crates/driver/Cargo.toml`), which depends on every compiler crate of the workspace: `dyigo-syntax`, `dyigo-load`, `dyigo-types2`, `dyigo-gccheck`, `dyigo-lower`, `dyigo-tir`, `dyigo-inline`, `dyigo-escape`, `dyigo-emit`, `dyigo-llvm`, `dyigo-pgo` and `dyigo-goobj`. The driver is the only place where these stages are wired together: it parses the command line into an `Options` value, loads and type checks a Go program, lowers it to TIR, runs the TIR optimisations, emits LLVM IR modules, compiles those modules to object files (in parallel, with an on-disk cache), and finally links them with the runtime library `libdyigo_rt.a` through `cc -fuse-ld=lld`.

Control enters at `crates/driver/src/main.rs:main`, which runs `run` on a thread with a 1 GiB stack ("Deeply nested programs need more than the default stack"). `run` dispatches on the first argument to one of the commands listed in `USAGE` (`check`, `build`, `run`, `test`, `escape`, `inline`, `emit-llvm`) or to the internal `llvm-compile` command that compiles one module in a child process. Output leaves the driver as diagnostics on stderr (via `print_errors`), as printed reports (`escape`, `inline`, `emit-llvm`), or as an executable written to `-o` (default: the stem of the first file or the directory). All exits go through `quit`, which also removes the cgo work directory `CGO_WORK`.

## Components

- [3.1 Command-Line Interface and Options](3-The-dyigo-Command-Driver/3.1-Command-Line-Interface-and-Options.md): `run`, `flag`, the `Options` struct, `-march`/`GOAMD64` levels, `-pgo`, `-tags`, `-I`, `-lang`.
- [3.2 Front-End Pipeline: Load, Check, Lower](3-The-dyigo-Command-Driver/3.2-Front-End-Pipeline-Load-Check-Lower.md): `loader`, `check`, `front_end` and `free_front_end`, from package loading through inlining, escape analysis and `dyigo_emit::emit`.
- [3.3 Object Generation, Caching and Parallelism](3-The-dyigo-Command-Driver/3.3-Object-Generation-Caching-and-Parallelism.md): `object`, the FNV-1a keyed `cache_dir`/`prune_cache`, `compile_apart` (`dyigo llvm-compile`), `Budget` and `parallel`.
- [3.4 Linking the Executable](3-The-dyigo-Command-Driver/3.4-Linking-the-Executable.md): `link`, cgo objects, the call-graph ordering file and the linker command line.
- [3.5 The dyigo test Subcommand](3-The-dyigo-Command-Driver/3.5-The-dyigo-test-Subcommand.md): `test.rs`, which compiles each package's test program in a child `dyigo test -one` process.
- [3.6 go:embed Resolution](3-The-dyigo-Command-Driver/3.6-go-embed-Resolution.md): `embed.rs:embeds`, which reads the files selected by `//go:embed` patterns.
- [3.7 Go Assembly Integration](3-The-dyigo-Command-Driver/3.7-Go-Assembly-Integration.md): `goasm.rs`, which assembles `.s` files of non-standard packages (and of standard-library packages with the overlay rule `asm`) and converts them with `dyigo_goobj`.
- [3.8 Compiler Memory Allocator](3-The-dyigo-Command-Driver/3.8-Compiler-Memory-Allocator.md): `pool.rs`, the `#[global_allocator]` with per-thread size-class free lists and `pool::release`.

## Subsystem diagram

```mermaid
flowchart TD
    MAIN["main.rs: main / run"] --> TEST["test.rs: test::main"]
    TEST -->|"child process dyigo test -one"| BUILD
    MAIN -->|"check"| CHECK
    MAIN -->|"build / run"| BUILD["main.rs: build"]
    MAIN -->|"escape / inline / emit-llvm"| FE
    BUILD --> FE["main.rs: front_end"]
    FE --> CHECK["main.rs: check"]
    CHECK --> LOAD["dyigo_load::Loader"]
    CHECK --> T2["dyigo_types2::Checker"]
    CHECK --> GCC["dyigo_gccheck"]
    CHECK --> EMB["embed.rs: embeds"]
    FE --> LOWER["dyigo_lower::lower"]
    FE --> OPT["dyigo_inline + dyigo_escape"]
    FE --> EMIT["dyigo_emit::emit"]
    BUILD --> LINK["main.rs: link"]
    LINK --> OBJ["main.rs: object + compile_apart"]
    OBJ -->|"child process dyigo llvm-compile"| LLVM["dyigo_llvm::compile"]
    LINK --> ASM["goasm.rs: assemble"]
    LINK --> CC["cc -fuse-ld=lld + libdyigo_rt.a"]
    POOL["pool.rs: Pool global allocator"] -.-> FE
```

## Data flow

1. **Argument parsing.** `crates/driver/src/main.rs:run` builds `Options::default()` and consumes the arguments: `-complete`, `-pkg` (only for `escape`/`inline`), the shared flags handled by `main.rs:flag`, `-o`, `-I path=source`, `-lang=`, `.go` files and a directory. `test` is handed off to `test.rs:main` before this loop. Details: [3.1](3-The-dyigo-Command-Driver/3.1-Command-Line-Interface-and-Options.md).
2. **Loading.** `main.rs:loader` creates a `dyigo_load::Loader` rooted at `goroot()` (`DYIGO_GOROOT`, or `reference/go`), applies the overlay from `overlay()` (`DYIGO_OVERLAY`, or `overlay/`), sets the build tags `purego`, `math_big_pure_go`, `amd64.vN`, `dyigo.zen3` and the user's `-tags`, enables cgo unless `CGO_ENABLED=0`, and finds the module by searching ancestors for `go.mod`. `main.rs:check` then calls `load_test`, `load_dir`, `load_paths` or `load_files`, and prepends the `runtime` package when code is to be generated.
3. **Checking.** `main.rs:check` runs `dyigo_syntax::branches::check_branches` and `dyigo_gccheck::directives` on non-standard files, stops on syntax errors, then type checks each package in import order with `Checker::check_package`. It resolves `//go:embed` files via `embed::embeds`, records assembly packages via `goasm::collect`, and runs `dyigo_gccheck::check` on clean non-standard packages. Its result is one `dyigo_lower::Package` per package. For `build`, it verifies a `main` package with a `main` function.
4. **Lowering and optimisation.** `main.rs:front_end` calls `dyigo_lower::lower`, then `free_front_end` drops the checker and the leaked syntax trees and `pool::release` returns memory. Unless `-O0`, `dyigo_inline::inline` runs (with PGO hints from `Options::profile`). It patches the globals `runtime.defaultGOROOT` and `internal/cpu.goamd64`, runs `dyigo_escape::analyze`, `dyigo_inline::split_loops`, tells the emitter whether LLVM will optimise via `dyigo_emit::set_optimize` (off at `-O0`), and finally `dyigo_emit::emit`, which yields `dyigo_emit::Modules`. Details: [3.2](3-The-dyigo-Command-Driver/3.2-Front-End-Pipeline-Load-Check-Lower.md).
5. **Object generation.** `main.rs:link` sorts modules largest first and, via `parallel`, calls `object` for each under a memory `Budget`. `object` hashes the IR plus compiler identity and target into a cache key, and on a miss calls `compile_apart`, which runs `dyigo llvm-compile` in a child process and retries with `-enable-implicit-null-checks=false` if that process crashes. Details: [3.3](3-The-dyigo-Command-Driver/3.3-Object-Generation-Caching-and-Parallelism.md).
6. **Linking.** `link` compiles cgo sources, adds cgo objects and `goasm::assemble` output, locates `libdyigo_rt.a` (`DYIGO_RT`, or next to the executable), writes the call graph as an ordering file, and runs the linker with `-fuse-ld=lld -no-pie -Wl,--gc-sections` plus `-lpthread -lm -ldl`. Details: [3.4](3-The-dyigo-Command-Driver/3.4-Linking-the-Executable.md).
7. **Running.** For `run`, `main.rs:run` builds into a `TempDir`, executes the program, and reports a non-zero exit as `exit status N`.

```mermaid
sequenceDiagram
    participant R as "main.rs run"
    participant B as "build"
    participant F as "front_end"
    participant C as "check"
    participant L as "link"
    participant K as "llvm-compile child"
    R->>B: Options and output path
    B->>F: front_end(o)
    F->>C: check(o, true)
    C-->>F: Checker, Vec of lower Package, cgo builds
    F-->>B: Modules, cgo builds
    B->>L: link(o, modules, builds, out, dir)
    L->>K: compile_apart per module (cache miss)
    K-->>L: object file
    L-->>B: cc -fuse-ld=lld result
```

## Shared data types

`Options` is the vocabulary shared by every command, including `test.rs`, which constructs its own and calls `crate::build` or `crate::check`:

```rust
// crates/driver/src/main.rs:Options (line 45)
#[derive(Clone)]
struct Options {
    files: Vec<PathBuf>,
    dir: Option<PathBuf>,
    out: Option<PathBuf>,
    opt: dyigo_llvm::OptLevel,
    /// Level of x86-64, 1 to 4 or ZEN3, and whether to use all features of this processor.
    level: u8,
    native: bool,
    /// A profile, "auto" or "off".
    pgo: String,
    lang: String,
    tags: Vec<String>,
    extra: Vec<(String, Source)>,
    /// All functions must have bodies.
    complete: bool,
    /// Import path of the package whose test program is wanted, instead of `files` or `dir`.
    test: Option<String>,
    /// Only print what the escape analysis decides.
    log_escape: bool,
    /// Only print what can be inlined.
    log_inline: bool,
    /// Import path of a package to be lowered with all its functions.
    library: Option<String>,
}
```

- Exactly one input source is used by `check`: `test` wins, then `dir`, then `library`, then `files`.
- `level` doubles as `GOAMD64` (via `go_level`, which caps `ZEN3` at 3) and as the LLVM target (via `target`, unless `native`).
- `pgo` defaults to `"auto"`, which reads `default.pgo` from `dir` only when not building a test; the profile is ignored at `-O0`.
- `lang` defaults to `"go1.27"`; `extra` holds `-I` mappings forwarded to `Loader::extra`.

The checker hands each package to the lowering as:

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

`files` are `'static` because the loader leaks each syntax tree; `free_front_end` reclaims them with `Box::from_raw` after lowering, deduplicating pointers because test variants of a package share files.

The emitter returns lazily materialised modules:

```rust
// crates/emit/src/units.rs:Modules (line 323)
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

```rust
// crates/emit/src/lib.rs:Module (line 192)
pub struct Module {
    pub name: String,
    pub ir: String,
}
```

The driver uses only `Modules::len`, `Modules::size` (for ordering and budgeting), `Modules::make(i)` (which produces a `Module` with its LLVM IR text), and `call_graph` (written to the linker's ordering file).

## Key design decisions

- **One process per LLVM module.** `compile_apart` re-invokes the driver as `dyigo llvm-compile` so that an LLVM 18 crash in the implicit-null-check pass only kills a child, which is then rerun without that pass.
- **Memory-bounded parallelism.** `Budget::limit` takes half of the available memory (the minimum of `/proc/meminfo` and cgroup v2 limits), divided by 12, clamped to 100 to 512 MB of IR text in flight; `DYIGO_BUDGET_MB` overrides it.
- **Content-addressed object cache.** Objects live in `DYIGO_CACHE`, `$XDG_CACHE_HOME/dyigo` or `~/.cache/dyigo`, keyed by a 128-bit FNV-1a hash; `prune_cache` keeps it under 2 GiB at most once an hour. `DYIGO_CACHE=off` disables it.
- **Front end freed before code generation.** `free_front_end` and `pool::release` drop the checker and syntax trees (about half the memory in use at that point) before LLVM runs.
- **No Go assembler for most of the standard library.** `loader` sets `purego` and `math_big_pure_go`; only non-standard packages, plus standard-library packages that the overlay marks with the rule `asm` (`Package::std_asm`), go through `goasm.rs` (see [3.7](3-The-dyigo-Command-Driver/3.7-Go-Assembly-Integration.md)).
- **Release and dev profiles abort on panic** (`panic = "abort"` in the workspace `Cargo.toml`), and the runtime crate `dyigo-rt` is always built at `opt-level = 3` because it "Goes into every compiled program."
- **Diagnostics mimic gc.** `print_errors` sorts errors, removes duplicates and keeps only the first syntax error per line, as `cmd/compile/internal/base` does.
- **Timing.** `DYIGO_TIMES` makes `time` print per-phase durations and RSS; `DYIGO_TRACE_MODULES` and `DYIGO_DUMP_MODULES` help reproduce LLVM crashes.

See also: [1 Overview](1-Overview.md), [2 Workspace and Build Configuration](2-Workspace-and-Build-Configuration.md), [5 Package Loading](5-Package-Loading.md), [9 Lowering to TIR](9-Lowering-to-TIR.md), [11 Code Generation (emit)](11-Code-Generation-emit.md), [12 LLVM Backend](12-LLVM-Backend.md).

Sources:
- `Cargo.toml`
- `crates/driver/Cargo.toml`
- `crates/driver/src/main.rs`
- `crates/driver/src/test.rs`
- `crates/driver/src/embed.rs`
- `crates/driver/src/goasm.rs`
- `crates/driver/src/pool.rs`
- `crates/lower/src/lib.rs`
- `crates/emit/src/lib.rs`
- `crates/emit/src/units.rs`

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
