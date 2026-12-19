# Overview

<details>
<summary>Relevant source files</summary>

- [`Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/Cargo.toml)
- [`.cargo/config.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/.cargo/config.toml)
- [`README.md`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/README.md)
- [`TODO.md`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/TODO.md)
- [`crates/driver/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/Cargo.toml)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)
- [`crates/lower/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/src/lib.rs)
- [`crates/tir/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/tir/src/lib.rs)
- [`crates/emit/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/lib.rs)
- [`crates/emit/src/units.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/emit/src/units.rs)
- [`crates/rt/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/rt/Cargo.toml)
- [`crates/rt/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/lib.rs)
- [`crates/llvm/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/llvm/src/lib.rs)
- [`crates/load/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/load/src/lib.rs)
- [`crates/gccheck/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/gccheck/src/lib.rs)
- [`crates/goobj/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/goobj/src/lib.rs)
- [`crates/pgo/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/pgo/src/lib.rs)
- [`crates/regex/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/regex/src/lib.rs)
- [`overlay/MANIFEST`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/overlay/MANIFEST)

</details>

dyigo is a compiler for Go 1.27.4 written in Rust. It parses and type-checks Go with Rust ports of gc's front end, lowers the program into its own typed intermediate representation (TIR), optimises it there, writes textual LLVM IR, and lets LLVM 18 produce x86-64 Linux object files that are linked against a Rust port of the Go runtime (`libdyigo_rt.a`). The README states the goal: programs that run faster than gc's output, at the cost of longer compile times. The official Go distribution is a git submodule at `reference/go` and serves as the "oracle" for all behaviour. The standard library is compiled from those sources, with the changes in `overlay/` applied.

Control enters through the `dyigo` binary (`crates/driver/src/main.rs:main`), which takes Go files, a directory or a package path, plus flags. Data moves through the workspace crates in a fixed order: syntax trees, then type-checked packages, then a TIR `Program`, then a set of LLVM IR `Modules`, then object files. It leaves as an executable built by `cc -fuse-ld=lld`, or as printed IR or analysis logs. When the program runs, the C `main` that `crates/emit` generates calls `rt_start` in `crates/rt`, and the Rust runtime takes over.

## Components

- [2 Workspace and Build Configuration](2-Workspace-and-Build-Configuration.md): the Cargo workspace with 16 member crates, build profiles (`panic = "abort"`, `dyigo-rt` at `opt-level = 3` even in dev builds), and forced frame pointers.
- [3 The dyigo Command (Driver)](3-The-dyigo-Command-Driver.md): `crates/driver`, the `dyigo` binary. It parses arguments, runs the pipeline, compiles modules in parallel with a cache, and links.
- [4 Syntax: Scanner, AST and Parser](4-Syntax-Scanner-AST-and-Parser.md): `crates/syntax`, a port of cmd/compile's syntax package, plus `SourceMap` positions and branch checks.
- [5 Package Loading](5-Package-Loading.md): `crates/load`, which finds packages, handles build tags, modules, vendoring, the overlay and cgo preprocessing.
- [6 Type Checker (types2)](6-Type-Checker-types2.md): `crates/types2`, a port of the official types2 checker, including generics and constants.
- [7 gc Compatibility Checks (gccheck)](7-gc-Compatibility-Checks-gccheck.md): `crates/gccheck`, the checks cmd/compile makes outside types2 (directives, linknames, size limits).
- [8 Typed Intermediate Representation (TIR)](8-Typed-Intermediate-Representation-TIR.md): `crates/tir`, a monomorphic IR in which calls are statements and types are interned.
- [9 Lowering to TIR](9-Lowering-to-TIR.md): `crates/lower`, which turns checked syntax trees into TIR.
- [10 TIR Optimizations](10-TIR-Optimizations.md): `crates/inline`, `crates/escape` and `crates/pgo`, which handle inlining, devirtualisation, loop splitting, escape analysis and profile hints.
- [11 Code Generation (emit)](11-Code-Generation-emit.md): `crates/emit`, which turns TIR into textual LLVM IR split into modules, plus type descriptors, itabs and the C `main`.
- [12 LLVM Backend](12-LLVM-Backend.md): `crates/llvm`, the only crate that talks to LLVM. It takes IR text and returns an object file.
- [13 Runtime (crates/rt)](13-Runtime-crates-rt.md): the Rust runtime, with the scheduler, stacks, signals, panics, cgo and accelerated primitives. It is built as a `staticlib`.
- [14 Standard Library Overlay](14-Standard-Library-Overlay.md): `overlay/` and `overlay/MANIFEST`, the replacements and file selections for standard library packages.
- [15 Official Test Runner (dyigo-testdir)](15-Official-Test-Runner-dyigo-testdir.md): `crates/testdir`, which runs `reference/go/test` and the types2 test data, using `crates/regex`.
- [16 Glossary](16-Glossary.md): terms used across the wiki.

Two small crates have no section of their own. `crates/goobj` reads Go object files written by gc's assembler and rewrites them as ELF objects (used by `crates/driver/src/goasm.rs`). `crates/regex` is a linear-time matcher for the regexp syntax that the official test suites use.

## Subsystem diagram

```mermaid
flowchart TD
    CLI["dyigo CLI: crates/driver main.rs"] --> LOAD["crates/load: Loader"]
    OVL["overlay/ + MANIFEST"] --> LOAD
    REF["reference/go: GOROOT sources"] --> LOAD
    LOAD --> SYN["crates/syntax: parser and AST"]
    SYN --> GCC["crates/gccheck: directives and limits"]
    SYN --> T2["crates/types2: Checker"]
    T2 --> GCC
    T2 --> LOW["crates/lower: lower()"]
    LOW --> TIR["crates/tir: Program"]
    TIR --> INL["crates/inline: inline, split_loops"]
    PGO["crates/pgo: Profile"] --> INL
    INL --> ESC["crates/escape: analyze"]
    ESC --> EMIT["crates/emit: emit() -> Modules"]
    PGO --> EMIT
    EMIT --> LLVM["crates/llvm: compile()"]
    LLVM --> LINK["driver link(): cc -fuse-ld=lld"]
    GOOBJ["crates/goobj: Go asm objects"] --> LINK
    RT["crates/rt: libdyigo_rt.a"] --> LINK
    LINK --> EXE["executable: main calls rt_start"]
```

## Data flow

The `build` command shows the whole path. `run` does the same into a temporary directory and then executes the result.

1. **Start.** `crates/driver/src/main.rs:main` spawns a thread with a 1 GiB stack, because deeply nested programs need it, and calls `run`. `run` sends `test` to `test::main`, handles the internal `llvm-compile` subcommand, and parses flags into `Options` (`-O0`, `-march=`, `-pgo=`, `-tags=`, `-lang=`, `-I`, `-o`).
2. **Load.** `crates/driver/src/main.rs:loader` builds a `dyigo_load::Loader` rooted at `goroot()` (`reference/go` or `DYIGO_GOROOT`). It applies `overlay()` (`overlay/` or `DYIGO_OVERLAY`), sets the `purego`, `math_big_pure_go`, `amd64.vN` and `dyigo.zen3` tags, configures cgo unless `CGO_ENABLED=0`, and detects `go.mod`. As with gc, cgo also covers the standard library's `net` and `os/user` (the `cgo` rule in `overlay/MANIFEST`), unless the tags `netgo` and `osusergo` are given. `check` loads the files, directory or test package, and adds `runtime` in front when code is to be generated.
3. **Syntax and gc checks.** For packages outside the standard library, `check` runs `dyigo_syntax::branches::check_branches` and `dyigo_gccheck::directives`. A syntax error stops the build here.
4. **Type check.** One `dyigo_types2::Checker` checks every package in import order (`c.check_package`). It collects `//go:embed` files (`embed::embeds`) and runs `dyigo_gccheck::check` on non-standard packages. The result is a list of `dyigo_lower::Package`.
5. **Lower.** `crates/driver/src/main.rs:front_end` calls `dyigo_lower::lower`, which produces a `dyigo_tir::Program`. Then `free_front_end` drops the checker and the syntax trees.
6. **Optimise TIR.** Unless `-O0` is given: `dyigo_inline::inline` (with optional PGO `Hints`), then `dyigo_escape::analyze`, then `dyigo_inline::split_loops`. The driver also patches the globals `runtime.defaultGOROOT` and `internal/cpu.goamd64`, which is cmd/link's job in gc.
7. **Emit.** `dyigo_emit::set_optimize` tells the emitter whether LLVM will optimise (not `-O0`), then `dyigo_emit::emit` returns `Modules`. This set of LLVM IR units also holds `@go.program`, the C `main`, and a profile-weighted `call_graph`.
8. **Compile objects.** `crates/driver/src/main.rs:link` orders modules largest first. It compiles them with `parallel` under a memory `Budget`, and each module goes through `object`, which uses a content-hashed cache in `~/.cache/dyigo`. `compile_apart` runs `dyigo llvm-compile` in a child process, which calls `dyigo_llvm::compile`. If LLVM crashes, it compiles again with `-enable-implicit-null-checks=false`.
9. **Link.** cgo objects and Go assembly objects (`goasm::assemble`) are added, then `cc -fuse-ld=lld -no-pie ... --gc-sections` links everything with `libdyigo_rt.a`, which is found next to the compiler or through `DYIGO_RT`, plus `-lpthread -lm -ldl`.
10. **Run.** The generated `main(argc, argv)` calls `rt_start(@go.program, argc, argv)` (`crates/emit/src/lib.rs:Emit::program`). `crates/rt/src/lib.rs:rt_start` checks the CPU level, then initialises the GC, stacks and signals, and enters `proc::run_main`.

```mermaid
sequenceDiagram
    participant D as "driver main.rs"
    participant L as "dyigo_load"
    participant C as "dyigo_types2"
    participant W as "dyigo_lower"
    participant O as "inline and escape"
    participant E as "dyigo_emit"
    participant V as "llvm-compile child"
    participant K as "cc with lld"
    D->>L: "loader(o) then load_dir or load_files"
    L-->>D: "Program with packages"
    D->>C: "check_package per package"
    C-->>D: "Vec of lower::Package"
    D->>W: "lower(checker, pkgs)"
    W-->>D: "tir::Program"
    D->>O: "inline, analyze, split_loops"
    D->>E: "emit(program, map, level, profile)"
    E-->>D: "Modules"
    D->>V: "compile_apart per module"
    V-->>D: "object files"
    D->>K: "objects plus libdyigo_rt.a"
    K-->>D: "executable"
```

## Shared data types

The front end passes checked packages to the lowering as `dyigo_lower::Package`:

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

`id` names the package in the checker. `files` are syntax trees that the loader leaked as `'static`, which is why `free_front_end` frees them by hand later. `init_order` comes from types2. `embeds` is filled only when building.

TIR's root type is the unit that the optimisers and the emitter work on:

```rust
// crates/tir/src/lib.rs:Program (line 27)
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

Functions, variables and globals are flat vectors indexed by `FuncId`, `VarId` and `GlobalId` (all `u32`). All types are interned in `types`. `hooks` must line up with the `Hooks` struct of the runtime. `targets` feeds devirtualisation. The emitter turns `start` into the start closure stored in `@go.program`.

The emitter produces modules that the driver compiles one at a time:

```rust
// crates/emit/src/lib.rs:Module (line 192)
pub struct Module {
    pub name: String,
    pub ir: String,
}
```

`Modules` (`crates/emit/src/units.rs:Modules`) holds the units. `len`, `size(i)` and `make(i)` hand out each module's text once. The public `call_graph` field gives `(caller, callee, weight)` triples, which the driver writes to a file for `--call-graph-ordering-file`.

The contract between generated code and the runtime is a C struct emitted as `@go.program`:

```rust
// crates/rt/src/lib.rs:Program
#[repr(C)]
pub struct Program {
    /// Func value that initialises all packages and calls main.main.
    pub start: *const Code,
    pub roots: *const Root,
    pub nroots: usize,
    pub itabs: *const u8,
    pub nitabs: usize,
    pub typelinks: *const u8,
    pub ntypelinks: usize,
    /// The processor that the code needs, see level.rs.
    pub level: usize,
    pub hooks: Hooks,
}
```

`roots` are the static data that holds heap pointers, for the GC. `level` is the x86-64 level that `rt_start` checks before anything runs. `hooks` are Go functions from `overlay/runtime` that the Rust runtime calls back, such as `main`, `error`, `goexit` and `schedinit`. The field layout must match the LLVM struct type written in `crates/emit/src/lib.rs:Emit::program`.

## Key design decisions

- **The oracle is the reference.** Comments throughout cite the gc source a piece of code follows, for example "Oracle: goamd64 in internal/buildcfg/cfg.go". `goroot()` points at `reference/go`.
- **The runtime is split between Rust and Go.** `overlay/MANIFEST` limits package `runtime` to the official allocator, GC, map, channel and similar files (`runtime: only malloc.go ...`). The scheduler, stacks and signals come from `crates/rt` and `overlay/runtime`. Rules marked `noarch` select the pure-Go variants of `internal/bytealg`, `math`, `hash/crc32` and `internal/runtime/gc/scan`.
- **Almost no gc assembler for the standard library.** The loader sets the `purego` and `math_big_pure_go` tags, and the overlay supplies Go or Rust replacements. The exception is standard library packages with the `asm` rule in `overlay/MANIFEST`, currently `crypto/internal/fips140/nistec` (P-256): the loader marks them `std_asm` and keeps their assembly, as with gc. Apart from those, only `.s` files outside the standard library are assembled, by the oracle's assembler, and converted by `crates/goobj`.
- **Textual IR and one LLVM crate.** `crates/emit` writes IR as strings. `crates/llvm` is the only crate that touches LLVM, loading the LLVM 18 shared library.
- **Modules are compiled in separate processes, with a cache.** Objects are cached under a 128-bit FNV-1a hash of compiler identity, target and IR text, and the cache is pruned to 2 GiB. A separate process lets the driver retry modules that crash LLVM.
- **The default target is "zen3".** By default the target is x86-64-v3 with AES, PCLMUL, VAES, VPCLMULQDQ, SHA and ADX (`crates/llvm/src/lib.rs:Target::level`), and the README says it is tuned for AMD Zen 3. `-march` or `GOAMD64` changes it, and `rt_start` refuses to run on a processor below the level the code needs.
- **Frame pointers everywhere.** `.cargo/config.toml` sets `-Cforce-frame-pointers=yes` because `crates/rt` walks stacks by frame pointer, including through its own code. Stacks are scanned conservatively.
- **The compiler manages its own memory.** The driver installs `pool::Pool` as `#[global_allocator]`, and `free_front_end` drops the front-end data before code generation.

Sources:
- `Cargo.toml`
- `.cargo/config.toml`
- `README.md`
- `TODO.md`
- `crates/driver/Cargo.toml`
- `crates/driver/src/main.rs`
- `crates/lower/src/lib.rs`
- `crates/tir/src/lib.rs`
- `crates/emit/src/lib.rs`
- `crates/emit/src/units.rs`
- `crates/rt/Cargo.toml`
- `crates/rt/src/lib.rs`
- `crates/llvm/src/lib.rs`
- `crates/load/src/lib.rs`
- `crates/gccheck/src/lib.rs`
- `crates/goobj/src/lib.rs`
- `crates/pgo/src/lib.rs`
- `crates/regex/src/lib.rs`
- `overlay/MANIFEST`

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
