# Driver and Build Pipeline
<details>
<summary>Relevant source files</summary>

- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/driver/src/main.rs)
- [`design/01-architecture.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/01-architecture.md)

</details>

The driver is the `dyigo` command (`crates/driver`, oracle `cmd/go` plus
`cmd/link`). It is the only crate that sees the whole compilation: it parses
the command line, configures the package loader, runs the front end
(load → check → lower → inline → escape → emit) in one process, compiles the
resulting per-package LLVM modules to object files in parallel with a
content-addressed object cache, and links them with the runtime static
library and any cgo objects into an executable. Control enters as
`dyigo <command> [flags] files.go | directory` and leaves as an executable, a
running program, printed LLVM IR, or diagnostics on stderr with a non-zero
exit status.

Per `design/01-architecture.md`, the driver initially resolves imports from
the standard library sources and a single module directory itself; the plan
is that dyigo eventually compiles the official `cmd/go`, which then drives it
through the normal `compile`/`link` tool interface, so module handling is
never reimplemented. That interface (`-V=full` version stamps, `-importcfg`,
`-buildid`, `-symabis`, `-pack`, embed configuration) is future work; today
the commands are `check`, `build`, `run`, `test`, `escape`, `inline` and
`emit-llvm` (`crates/driver/src/main.rs:USAGE`).

## Components

- [2.1 The dyigo Command](2-Driver-and-Build-Pipeline/2.1-The-dyigo-Command.md) — command dispatch, flags, loader configuration, the check/front-end pipeline, object cache and linking.
- [2.2 Parallel Compilation Pool](2-Driver-and-Build-Pipeline/2.2-Parallel-Compilation-Pool.md) — parallel LLVM compilation under a memory budget, and the compiler's own free-list allocator (`pool.rs`) whose chunks are released between phases.
- [2.3 Embedding and the dyigo test Command](2-Driver-and-Build-Pipeline/2.3-Embedding-and-the-dyigo-test-Command.md) — `//go:embed` pattern resolution and the `dyigo test` runner that compiles each package in its own process.

## Subsystem diagram

```mermaid
flowchart TD
    CLI["dyigo command line"] --> RUN["main.rs: run, flag parsing"]
    RUN --> TEST["test.rs: dyigo test"]
    RUN --> LOADER["loader: goroot, overlay, tags, module, cgo"]
    LOADER --> LOAD["crates/load: Loader, Program"]
    LOAD --> CHECK["check: types2 Checker plus gccheck"]
    CHECK --> EMBED["embed.rs: //go:embed contents"]
    CHECK --> LOWER["crates/lower to TIR"]
    LOWER --> OPT["crates/inline, then crates/escape"]
    OPT --> EMIT["crates/emit: Modules of LLVM IR text"]
    EMIT --> PAR["parallel: largest modules first, Budget"]
    PAR --> CACHE["object cache, FNV-1a 128 hash"]
    CACHE --> LLVM["crates/llvm: compile to .o"]
    LLVM --> LINK["link: cc or cgo linker, lld"]
    RT["libdyigo_rt.a next to the compiler"] --> LINK
    LINK --> EXE["executable or run"]
    POOL["pool.rs: global allocator"] -.-> RUN
```

## Data flow

1. `crates/driver/src/main.rs:main` spawns the real work on a thread with a
   1 GiB stack (deeply nested programs need more than the default) and maps a
   panic in that thread to exit status 2.
2. `crates/driver/src/main.rs:run` dispatches `test` to `test.rs` before any
   other flag parsing; the remaining commands share one `Options` value built
   from the flags (optimisation level, x86-64 level, language version, build
   tags, `-I` package sources, PGO profile).
3. `crates/driver/src/main.rs:loader` turns `Options` into a configured
   `dyigo_load::Loader`: goroot and overlay locations, build tags (`purego`,
   `math_big_pure_go`, `amd64.vN`, `dyigo.zen3`, user tags), the cgo tool if
   `CGO_ENABLED` allows it, and the enclosing module found by walking up from
   the target directory looking for `go.mod`.
4. `crates/driver/src/main.rs:check` loads the program (files, directory,
   library package, or test variant), forces the `runtime` package in when
   code will be generated, reports syntax/import errors, runs branch and
   directive checks on non-std files, then type-checks package by package in
   import order with `dyigo_types2::Checker`, collecting `//go:embed`
   contents and running `dyigo_gccheck::check` where the package is clean.
5. `crates/driver/src/main.rs:front_end` lowers to TIR, frees the checker and
   syntax trees (about half the memory at that point) and releases allocator
   chunks, then inlines (unless `-O0`), patches the `runtime.defaultGOROOT`
   and `internal/cpu.goamd64` globals, runs escape analysis, and emits LLVM
   modules. The `escape` and `inline` commands stop inside this pipeline and
   print their decisions instead.
6. `crates/driver/src/main.rs:link` compiles modules to objects in parallel,
   largest first, under a 100 MiB budget on the summed IR text size, reusing
   cached objects keyed by a hash of the IR, target, compiler version and
   compiler file identity; cgo C/C++ compilations run through the same
   parallel helper.
7. Finally it invokes `cc` (or the cgo linker) with `-fuse-ld=lld`, `-no-pie`,
   `--gc-sections` and a call-graph ordering file when the emitter produced
   one, linking the objects, `libdyigo_rt.a`, exported dynamic symbols and
   cgo linker flags. `run` then executes the result from a temporary
   directory and propagates its exit status.

## Shared data types

`Options` is the value every stage of the driver shares; it is built once in
`run` (or in `test.rs`, which reuses it for its child processes) and cloned
where a variant is needed.

`crates/driver/src/main.rs:Options`

```rust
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

The input is exactly one of `files` (a `.go` file list), `dir` (a package
directory), `library` (an import path for the `escape`/`inline -pkg` modes)
or `test` (an import path whose test program is wanted); `run` rejects the
command line if none of the first three is present. `level` is the x86-64
level (1–4 or the `ZEN3` constant) and `native` says to use all features of
the build machine; `Options::go_level` clamps it to the `GOAMD64` value the
program itself should observe (Zen 3 reports 3). `extra` holds the `-I`
mappings from import path to `dyigo_load::Source`, which take precedence over
all other package resolution. `complete`, `log_escape` and `log_inline` are
mode switches consumed inside `check` and `front_end` rather than separate
code paths. Defaults (`Options::default`) are optimised code, the
`GOAMD64`-derived level (Zen 3 when unset), `pgo = "auto"` and
`lang = "go1.27"`.

The other values crossing component boundaries are owned by neighbouring
crates: `dyigo_load::Program` (packages in import order plus syntax and
import errors) flows from the loader into `check`, `Vec<dyigo_lower::Package>`
plus the `Checker` flow into lowering, and `dyigo_emit::Modules` (one textual
LLVM module per package, with sizes and a call graph) flows into `link`,
alongside `Vec<cgo::Build>` describing the C side of cgo packages.

## Key design decisions

- **Whole program in one process.** Until separate compilation exists, the
  driver compiles the whole program itself; the unit of LLVM compilation is
  one module per package, with generic instantiations and unnamed type
  descriptors emitted as `linkonce_odr` in the using module
  (`design/01-architecture.md`). The object cache is the mitigation for
  rebuild cost: an object's key hashes everything it depends on, so unchanged
  packages are not recompiled.
- **Memory is managed in phases.** The compiler's global allocator is a
  per-thread free-list pool (`pool.rs`); after lowering, the checker and
  syntax trees are dropped and empty allocator chunks are returned to the
  system before LLVM works, and again after emission. Parallel LLVM
  compilation is bounded by a budget on total IR size because LLVM needs
  roughly twelve times the text size.
- **Errors mimic gc.** `print_errors` sorts diagnostics, removes duplicates
  and keeps only the first syntax error per line, as
  `cmd/compile/internal/base` does; version-requirement errors are annotated
  with where the language version came from. A few stdlib "imported and not
  used" errors caused by the overlay are suppressed.
- **Exit statuses are part of the interface.** Usage errors exit 2, ordinary
  failures 1, a compiler panic 2, and `dyigo test` child processes use 3 for
  setup failure and 4 for "no test files" so the parent can classify results
  without parsing output.
- **The runtime library travels with the compiler.** `link` expects
  `libdyigo_rt.a` next to the `dyigo` executable (overridable with
  `DYIGO_RT`) and fails with a "build the whole workspace first" message if it
  is absent. Likewise the goroot defaults to `reference/go` relative to the
  driver crate and the overlay to `overlay/`, both overridable by
  environment variables (`DYIGO_GOROOT`, `DYIGO_OVERLAY`).

Sources:
- `crates/driver/src/main.rs`
- `design/01-architecture.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
