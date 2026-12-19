# Workspace and Build Configuration

<details>
<summary>Relevant source files</summary>

- [`Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/Cargo.toml)
- [`Cargo.lock`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/Cargo.lock)
- [`.cargo/config.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/.cargo/config.toml)
- [`.gitmodules`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/.gitmodules)
- [`README.md`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/README.md)
- [`crates/driver/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/driver/Cargo.toml)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)
- [`crates/emit/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/emit/Cargo.toml)
- [`crates/emit/src/runtime.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/runtime.rs)
- [`crates/escape/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/escape/Cargo.toml)
- [`crates/gccheck/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/gccheck/Cargo.toml)
- [`crates/goobj/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/goobj/Cargo.toml)
- [`crates/inline/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/inline/Cargo.toml)
- [`crates/llvm/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/llvm/Cargo.toml)
- [`crates/llvm/build.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/llvm/build.rs)
- [`crates/llvm/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/llvm/src/lib.rs)
- [`crates/load/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/load/Cargo.toml)
- [`crates/lower/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/lower/Cargo.toml)
- [`crates/pgo/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/pgo/Cargo.toml)
- [`crates/regex/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/regex/Cargo.toml)
- [`crates/rt/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/rt/Cargo.toml)
- [`crates/rt/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/lib.rs)
- [`crates/rt/src/level.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/rt/src/level.rs)
- [`crates/rt/src/symtab.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/symtab.rs)
- [`crates/syntax/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/syntax/Cargo.toml)
- [`crates/testdir/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/testdir/Cargo.toml)
- [`crates/tir/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/tir/Cargo.toml)
- [`crates/types2/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/types2/Cargo.toml)

</details>

dyigo is a single Cargo workspace of 16 crates under `crates/`. The root `Cargo.toml` names the members, shares one version, edition and licence file among them, and sets build profiles. The most notable setting is that the runtime crate `dyigo-rt` is optimised at `opt-level = 3` even in debug builds, because it is linked into every Go program dyigo compiles. `.cargo/config.toml` forces frame pointers into all Rust code so the runtime can walk stacks. `crates/llvm/build.rs` finds the LLVM 18 shared library at build time; dyigo needs only `libLLVM.so`, not the LLVM development headers. A plain `cargo build` produces two artifacts that must sit side by side: the compiler binary `dyigo` from `crates/driver`, and the static library `libdyigo_rt.a` from `crates/rt`. The driver finds that library next to its own executable when it links a program.

## Responsibilities

- **Workspace membership**: `Cargo.toml` `[workspace] members` lists the 16 crates: `llvm`, `syntax`, `load`, `rt`, `driver`, `testdir`, `types2`, `tir`, `lower`, `inline`, `escape`, `emit`, `gccheck`, `regex`, `pgo` and `goobj`. It uses `resolver = "2"`.
- **Shared package metadata**: `[workspace.package]` sets `version = "0.1.0"`, `edition = "2021"` and `license-file = "LICENSE"`. Every member inherits these with `version.workspace = true`, `edition.workspace = true` and `license-file.workspace = true`.
- **Build profiles**: both `dev` and `release` use `panic = "abort"`. `dev` uses `opt-level = 1`, and `release` keeps `debug = 1`. Per-package overrides make `dyigo-rt` fast in dev builds and turn off debug info for `gimli` and `addr2line`.
- **Frame pointers**: `.cargo/config.toml` adds `-Cforce-frame-pointers=yes` to `rustflags` for the whole build.
- **Locating LLVM**: `crates/llvm/build.rs:main` looks for `libLLVM` 18 and tells rustc to link it as a dynamic library.
- **Building the runtime as a static archive**: `crates/rt/Cargo.toml` declares `crate-type = ["staticlib", "rlib"]` with library name `dyigo_rt`. This produces `libdyigo_rt.a`, which the driver passes to the system linker.
- **Pinning third-party dependencies**: `Cargo.lock` (lockfile `version = 4`, 24 packages) pins the only external crates: `num-bigint`, `num-traits`, `num-rational`, `num-integer`, `autocfg`, `libc`, `addr2line` and `gimli`.

## Processing flow

### Build and link pipeline

The diagram traces what `cargo build` does with this configuration, and how the build outputs are used when `dyigo build` links a Go program (`crates/driver/src/main.rs`, at the end of the build path).

```mermaid
flowchart TD
    A["cargo build (workspace root)"] --> B[".cargo/config.toml: -Cforce-frame-pointers=yes"]
    B --> C["crates/llvm/build.rs main()"]
    C --> D{"DYIGO_LLVM_LIB set?"}
    D -->|yes| E["candidate: $DYIGO_LLVM_LIB"]
    D -->|no| F["candidates: /usr/lib/llvm-18/lib, /usr/lib/x86_64-linux-gnu, /usr/lib64"]
    E --> G{"first existing path"}
    F --> G
    G -->|none| H["panic: libLLVM 18 not found"]
    G -->|found| I["cargo:rustc-link-lib=dylib:+verbatim=..."]
    I --> J["target/*/dyigo (crates/driver)"]
    A --> K["crates/rt: staticlib + rlib, opt-level 3 in dev"]
    K --> L["target/*/libdyigo_rt.a"]
    J --> M["dyigo build: resolve DYIGO_RT or exe dir/libdyigo_rt.a"]
    L --> M
    M -->|missing| N["error: build the whole workspace first"]
    M -->|exists| O["cc -fuse-ld=lld ... objs + libdyigo_rt.a -lpthread -lm -ldl"]
```

`build.rs` adds the `DYIGO_LLVM_LIB` candidate first, so an explicit setting always wins over the system directories. For each directory it tries two file names, `libLLVM.so.18.1` and `libLLVM-18.so`. It takes the first path that exists. It emits `cargo:rustc-link-search=native=<parent dir>` and links the file by its exact name with the `+verbatim` modifier, so the versioned `.so` name is used as is and no unversioned `libLLVM.so` symlink (which the dev package would provide) is needed. `cargo:rerun-if-env-changed=DYIGO_LLVM_LIB` reruns the script when that variable changes.

### Crate dependency graph

Internal path dependencies from the member `Cargo.toml` files. `dyigo-rt`, `dyigo-llvm`, `dyigo-regex`, `dyigo-goobj` and `dyigo-syntax` depend on no other workspace crate.

```mermaid
flowchart LR
    driver["dyigo (crates/driver)"]
    testdir["dyigo-testdir"]
    syntax["dyigo-syntax"]
    load["dyigo-load"]
    regex["dyigo-regex"]
    types2["dyigo-types2"]
    gccheck["dyigo-gccheck"]
    tir["dyigo-tir"]
    lower["dyigo-lower"]
    inline["dyigo-inline"]
    escape["dyigo-escape"]
    emit["dyigo-emit"]
    pgo["dyigo-pgo"]
    goobj["dyigo-goobj"]
    llvm["dyigo-llvm"]
    rt["dyigo-rt (staticlib)"]

    driver --> syntax & load & goobj & types2 & gccheck & lower & tir & inline & escape & emit & pgo & llvm
    testdir --> syntax & load & types2 & regex
    load --> syntax & regex
    types2 --> syntax
    gccheck --> syntax & types2
    tir --> syntax
    lower --> syntax & types2 & tir
    pgo --> syntax
    inline --> pgo & tir
    escape --> tir
    emit --> pgo & syntax & tir
```

The order of the compiler pipeline shows in the graph: `syntax` -> `load` -> `types2` (and `gccheck`) -> `lower` -> `tir` -> `inline`/`escape` -> `emit` -> `llvm`. The driver depends on all of them directly. `dyigo-rt` is not a Cargo dependency of the driver at all. It reaches compiled programs only through the linker, as the first diagram shows.

## Key files

| File | Role |
|---|---|
| `Cargo.toml` | Workspace root: `[workspace] members`, `[workspace.package]`, `[profile.dev]`, `[profile.release]`, and per-package profile overrides for `dyigo-rt`, `gimli` and `addr2line` |
| `.cargo/config.toml` | `[build] rustflags = ["-Cforce-frame-pointers=yes"]`, needed because `crates/rt` walks stacks by frame pointer |
| `Cargo.lock` | Lockfile v4 pinning `addr2line 0.27.1`, `gimli 0.34.1`, `libc 0.2.191`, `num-bigint 0.4.8`, `num-integer 0.1.47`, `num-rational 0.4.2`, `num-traits 0.2.19`, `autocfg 1.5.1` |
| `crates/llvm/build.rs:main` | Finds `libLLVM` 18 (`SUPPORTED = "18"`) and emits the link search path and verbatim dylib link |
| `crates/llvm/Cargo.toml` | `dyigo-llvm`: no dependencies, because it binds LLVM's C API through `extern "C"` blocks (`crates/llvm/src/lib.rs`) |
| `crates/rt/Cargo.toml` | `dyigo-rt`, lib name `dyigo_rt`, `crate-type = ["staticlib", "rlib"]`, deps `addr2line` (no default features) and `libc` |
| `crates/driver/Cargo.toml` | Package `dyigo`, which builds the `dyigo` binary, with path deps on 12 workspace crates |
| `crates/testdir/Cargo.toml` | Package `dyigo-testdir`, the official-test runner binary, which depends on the front end only (`syntax`, `load`, `types2`, `regex`) |
| `crates/types2/Cargo.toml` | Depends on `num-bigint`, `num-rational`, `num-traits` and `num-integer` for exact constant arithmetic |
| `crates/lower/Cargo.toml`, `crates/tir/Cargo.toml` | Also depend on `num-bigint` (and `lower` on `num-traits`) for untyped constants |
| `crates/driver/src/main.rs` | Looks up `libdyigo_rt.a` (env `DYIGO_RT`, else next to `current_exe()`) and links it into every program |
| `.gitmodules` | Submodule `reference/go` (the official Go tree, `ignore = dirty`), fetched by `git submodule update --init` before building |

## Public API / entry points

Build-time knobs that users and other code depend on:

| Knob | Where read | Effect |
|---|---|---|
| `DYIGO_LLVM_LIB` | `crates/llvm/build.rs:main` | Full path of the `libLLVM` 18 `.so` file. It is tried before the built-in directories, and `rerun-if-env-changed` reruns the script when it changes. |
| `DYIGO_RT` | `crates/driver/src/main.rs` (link step) | Overrides the path of `libdyigo_rt.a`. By default it is `current_exe().parent()/libdyigo_rt.a`. |
| `cargo build` / `cargo build --release` | README "Installing and using it on your own code" | Puts `dyigo`, `dyigo-testdir` and `libdyigo_rt.a` together in `target/debug` or `target/release` |

The build script's output lines are its whole interface to Cargo:

```rust
println!("cargo:rerun-if-env-changed=DYIGO_LLVM_LIB");
println!("cargo:rustc-link-search=native={}", path.parent().unwrap().display());
println!("cargo:rustc-link-lib=dylib:+verbatim={}", path.file_name().unwrap().to_str().unwrap());
```
(`crates/llvm/build.rs:main`)

The runtime lookup in the driver:

```rust
// The runtime library is installed next to the compiler.
let rt = std::env::var_os("DYIGO_RT").map(PathBuf::from).unwrap_or_else(|| {
    std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("libdyigo_rt.a"))).unwrap_or_default()
});
if !rt.exists() {
    return Err(format!("runtime library {} not found; build the whole workspace first", rt.display()));
}
```
(`crates/driver/src/main.rs`)

## Internal structure

### Root manifest (verbatim)

```toml
[workspace]
resolver = "2"
members = ["crates/llvm", "crates/syntax", "crates/load", "crates/rt", "crates/driver", "crates/testdir", "crates/types2", "crates/tir", "crates/lower", "crates/inline", "crates/escape", "crates/emit", "crates/gccheck", "crates/regex", "crates/pgo", "crates/goobj"]

[workspace.package]
version = "0.1.0"
edition = "2021"
license-file = "LICENSE"

[profile.dev]
panic = "abort"
opt-level = 1

[profile.release]
panic = "abort"
debug = 1

# Goes into every compiled program.
[profile.dev.package.dyigo-rt]
opt-level = 3
debug = "line-tables-only"
[profile.dev.package.gimli]
debug = false
[profile.dev.package.addr2line]
debug = false
```
(`Cargo.toml`)

What the profile settings do:

- **`panic = "abort"` in both profiles.** No unwinding tables or landing pads are generated for Rust code. This fits with `dyigo-rt` being linked into Go programs, whose generated functions are emitted `nounwind` (`crates/emit/src/runtime.rs:ATTRS`). A panic in the compiler or runtime ends the process.
- **`dev` `opt-level = 1`.** Debug builds of the compiler get light optimisation instead of Cargo's default `opt-level = 0`. The manifest gives no reason.
- **`release` `debug = 1`.** Release binaries keep limited debug info (line tables and function names) instead of none. The manifest gives no reason.
- **`[profile.dev.package.dyigo-rt]` `opt-level = 3`, `debug = "line-tables-only"`.** The comment "Goes into every compiled program" gives the reason: even a debug build of dyigo links an optimised runtime into user programs, so the speed of Go programs does not depend on how the compiler was built. Line tables are kept for symbolisation.
- **`gimli` and `addr2line` `debug = false`.** These are the DWARF readers the runtime uses for symbolising stack traces (`crates/rt/src/symtab.rs` uses `addr2line::Context` and `addr2line::gimli`). Removing their own debug info keeps `libdyigo_rt.a`, and every program linked against it, smaller.

### Frame pointers everywhere

```toml
# crates/rt walks stacks by frame pointer, through its own code as well.
[build]
rustflags = ["-Cforce-frame-pointers=yes"]
```
(`.cargo/config.toml`)

`crates/rt/src/symtab.rs:walk` follows the frame-pointer chain. Its doc comment states the invariant: "All code of generated functions and of this library keeps frame pointers." Generated code gets `"frame-pointer"="all"` from `crates/emit/src/runtime.rs:ATTRS`. The Rust side gets it from this flag. Because the flag is in `[build] rustflags`, it applies to every crate in the build, including `libc`, `addr2line` and `gimli`, not only `dyigo-rt`. A build that drops this config, for example one that sets `RUSTFLAGS` (which replaces `build.rustflags` in Cargo), would produce a runtime whose stack walks break when they cross Rust frames.

### The runtime crate as a static library

```toml
[lib]
name = "dyigo_rt"
crate-type = ["staticlib", "rlib"]

[dependencies]
addr2line = { version = "0.27.1", default-features = false }
libc = "0.2"
```
(`crates/rt/Cargo.toml`)

- `staticlib` produces `libdyigo_rt.a`, which the driver puts on the `cc -fuse-ld=lld` command line after the program's object files, followed by `-lpthread -lm -ldl`.
- `rlib` also makes the crate usable as an ordinary Rust library dependency.
- `addr2line` with `default-features = false` avoids pulling in its optional extras. The lockfile shows `gimli` as its only dependency.

### dyigo-llvm: no Rust dependencies, one shared source file

`crates/llvm/Cargo.toml` has no `[dependencies]`. The crate declares LLVM C API functions in `extern "C"` blocks (`crates/llvm/src/lib.rs`, `keep.rs`, `late.rs`), and the build script supplies the library to link. It also compiles the runtime's CPU-level file into itself:

```rust
#[path = "../../rt/src/level.rs"]
mod level;

pub use level::{has, ZEN3};
```
(`crates/llvm/src/lib.rs`)

So `crates/rt/src/level.rs:has` and `ZEN3` are the same source in the compiler (which picks target features) and the runtime (which checks the processor at startup). The header of `level.rs` says so: "Also part of crates/llvm."

### Binaries produced

| Package | Directory | Binary | Purpose |
|---|---|---|---|
| `dyigo` | `crates/driver` | `dyigo` | The compiler command, see [3 The dyigo Command (Driver)](3-The-dyigo-Command-Driver.md) |
| `dyigo-testdir` | `crates/testdir` | `dyigo-testdir` | Runner for `reference/go/test` and the type-checker test data, see [15 Official Test Runner (dyigo-testdir)](15-Official-Test-Runner-dyigo-testdir.md) |
| `dyigo-rt` | `crates/rt` | `libdyigo_rt.a` | Runtime linked into every program, see [13 Runtime (crates/rt)](13-Runtime-crates-rt.md) |

All other members are libraries. The pages for each stage start at [4 Syntax: Scanner, AST and Parser](4-Syntax-Scanner-AST-and-Parser.md) and go through [12 LLVM Backend](12-LLVM-Backend.md).

## Edge cases and invariants

- **Only LLVM 18 is supported.** `SUPPORTED` is hard-coded as `"18"` in `crates/llvm/build.rs`. The search covers only `libLLVM.so.18.1` and `libLLVM-18.so` in three Linux directories, `/usr/lib/llvm-18/lib`, `/usr/lib/x86_64-linux-gnu` and `/usr/lib64`. Other platforms or layouts need `DYIGO_LLVM_LIB`. If nothing matches, the build script panics with `libLLVM 18 not found; install libllvm18 or set DYIGO_LLVM_LIB to the .so file`.
- **`DYIGO_LLVM_LIB` is not validated.** It is just the first candidate. If that path does not exist, the script quietly falls back to the system directories instead of reporting an error.
- **The runtime must be built with the compiler.** The driver has no Cargo dependency on `dyigo-rt`. Building only the driver (`cargo build -p dyigo`) therefore leaves no `libdyigo_rt.a` next to the binary, and linking fails with `runtime library ... not found; build the whole workspace first`. The README notes the same thing: the compiler "finds `libdyigo_rt.a` next to its own executable", and a symbolic link to the binary works "because the runtime library is found next to the real file".
- **The source tree is needed at run time.** The README says to keep the clone where it is: the compiler "finds `reference/go`, `overlay/` and `target/oracle` through the path of the clone, fixed at build time". For the overlay, see [14 Standard Library Overlay](14-Standard-Library-Overlay.md).
- **The `reference/go` submodule** is declared with `ignore = dirty` in `.gitmodules`, and the README's build steps run `git submodule update --init` (about 1 GB) before `cargo build --release`, followed by `tools/build-oracle.sh`, which builds gc 1.27.4 into `target/oracle`.
- **External toolchain prerequisites** listed in the README: Rust (stable), a C compiler, `lld` (the driver passes `-fuse-ld=lld`), the LLVM 18 shared library with no development files, and an installed Go (1.24.6 or later) to build gc's tools once. dyigo uses gc's `cgo` tool and assembler from `target/oracle`; without them, programs that need `cgo` (such as those using `net` or `os/user`) or third-party `.s` files fail to build, unless `CGO_ENABLED=0` is set or the tools are named with `DYIGO_CGO` and `DYIGO_ASM`.
- **Version lockstep.** Every crate inherits `version = "0.1.0"` from `[workspace.package]`, so `Cargo.lock` lists all 16 workspace packages at `0.1.0`. The 8 registry packages make up the total of 24.

Sources:
- `Cargo.toml`
- `Cargo.lock`
- `.cargo/config.toml`
- `.gitmodules`
- `README.md`
- `crates/driver/Cargo.toml`
- `crates/driver/src/main.rs`
- `crates/emit/Cargo.toml`
- `crates/emit/src/runtime.rs`
- `crates/escape/Cargo.toml`
- `crates/gccheck/Cargo.toml`
- `crates/goobj/Cargo.toml`
- `crates/inline/Cargo.toml`
- `crates/llvm/Cargo.toml`
- `crates/llvm/build.rs`
- `crates/llvm/src/lib.rs`
- `crates/load/Cargo.toml`
- `crates/lower/Cargo.toml`
- `crates/pgo/Cargo.toml`
- `crates/regex/Cargo.toml`
- `crates/rt/Cargo.toml`
- `crates/rt/src/lib.rs`
- `crates/rt/src/level.rs`
- `crates/rt/src/symtab.rs`
- `crates/syntax/Cargo.toml`
- `crates/testdir/Cargo.toml`
- `crates/tir/Cargo.toml`
- `crates/types2/Cargo.toml`

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
