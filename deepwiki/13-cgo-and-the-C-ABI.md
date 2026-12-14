# cgo and the C ABI

<details>
<summary>Relevant source files</summary>

- [`crates/load/src/cgo.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/load/src/cgo.rs)
- [`design/05-cgo-abi.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/05-cgo-abi.md)

</details>

dyigo's cgo support aims for the same ABI as go1.27.4 in everything C can observe: layout, size and alignment of Go types shared with C and the contents of `_cgo_export.h`; symbols and prototypes of `//export` functions; the contract of the C side of `runtime/cgo` (`crosscall2`, `_cgo_init`, `_cgo_thread_start`, `_cgo_topofstack`, `_cgo_panic`, …); and the artefacts of `-buildmode=c-archive` and `c-shared` (`design/05-cgo-abi.md`). The strategy that makes this tractable is to not reimplement the hard parts: the official `cmd/cgo` tool is used unchanged, so for a call `C.f(x)` the generated C wrapper `_cgo_<hash>_Cfunc_f(void *v)` — compiled by the C compiler — unpacks the argument struct and calls `f`, and C's calling convention is handled by the C compiler, never by dyigo. Programs using cgo always link with the C compiler, so the `-dynimport` step for internal linking is not needed.

What dyigo itself provides is the two ends around that tool. At build time, `crates/load/src/cgo.rs` does what `runCgo` of `cmd/go` does — collects `#cgo` lines, checks their flags with the same tables, asks `pkg-config`, runs the tool, and hands the generated Go files back to the loader to parse in place of the originals, with `//line` comments preserving positions; the driver then compiles the package's C, C++, Objective-C, Fortran and `.S` files in parallel and links with the C++ compiler if any C++ is present. At run time, `crates/rt` and the overlay's `runtime`/`runtime/cgo` Go code implement the thread and stack contract: C functions run on `g0` (the thread's stack) via `runtime.cgocall`, callbacks re-enter the goroutine through `crosscall2`, and threads created by C acquire an M on their first callback. Control enters the subsystem when the loader meets a package importing `"C"` (or a package with foreign-language files), and leaves it as ordinary Go files plus a `Build` record of objects, linker flags and exported symbols for the driver.

## Components

- [13.1 cgo Processing in the Loader](13-cgo-and-the-C-ABI/13.1-cgo-Processing-in-the-Loader.md) — `crates/load/src/cgo.rs`: `#cgo` line collection and flag checking, `pkg-config`, running the official cgo tool, classifying foreign files, and producing the per-package `Build` (sources, flags, objects, ldflags, exports) the driver compiles and links.
- [13.2 Runtime and Overlay cgo Support](13-cgo-and-the-C-ABI/13.2-Runtime-and-Overlay-cgo-Support.md) — the run-time contract: `overlay/runtime/cgo_dyigo.go`, `overlay/runtime/cgo/cgo_dyigo.go` and the `crates/rt` side — `cgocall`/`crosscall2` stack switching, C-created threads (`needm`/`dropm`), template thread, `_cgo_*` entry points, panic and signal behavior across the boundary.

## Subsystem diagram

```mermaid
flowchart TD
    PKG["package importing C<br/>preambles with #cgo lines"]
    LOADER["crates/load loader<br/>separates cgo files and foreign files"]
    CGORS["crates/load/src/cgo.rs<br/>Lines, check_flags, pkg_config"]
    TOOL["official cmd/cgo tool<br/>DYIGO_CGO or oracle toolchain"]
    GEN["generated Go files<br/>_cgo_gotypes.go, stem.cgo1.go"]
    BUILD["cgo::Build<br/>sources, flags, objects, ldflags, exports"]
    DRIVER["driver<br/>parallel C compile, link via C compiler"]
    EMIT["crates/emit<br/>cgo_unsafe_args frames, export symbols"]
    RT["crates/rt cgo support<br/>cgocall, crosscall2, needm"]
    OVERLAY["overlay/runtime and overlay/runtime/cgo<br/>Go side of the contract"]
    CCODE["C code<br/>wrappers _cgo_hash_Cfunc_f"]

    PKG --> LOADER
    LOADER --> CGORS
    CGORS --> TOOL
    TOOL --> GEN
    GEN --> LOADER
    CGORS --> BUILD
    BUILD --> DRIVER
    DRIVER --> CCODE
    LOADER --> EMIT
    EMIT --> RT
    OVERLAY --> RT
    RT --> CCODE
    CCODE --> RT
```

## Data flow

1. The loader separates a package's files into those importing `"C"`, foreign-language files (`.c`, `.cc`/`.cpp`/`.cxx`, `.m`, `.f`/`.F`/`.for`/`.f90`, `.S`, `.syso`), and ordinary Go files. Packages outside the standard library get the `cgo` build tag unless `CGO_ENABLED=0`; standard-library packages are built as with `CGO_ENABLED=0` except where `overlay/MANIFEST` has the `cgo` rule (`cmd/cgo/internal/...`, the cgo tests). A foreign file in a package that does not use cgo is an error; `.syso` objects alone still produce a `Build`.
2. `crates/load/src/cgo.rs:Cgo::run` extracts the `#cgo` lines from the import-`"C"` preambles (`preambles`, `Lines::add`), honoring build constraints on each line and expanding `${SRCDIR}`. Flags are validated against the same allow tables `cmd/go` uses (`check_flags`), combined with the environment (`CGO_CFLAGS`, `CGO_LDFLAGS_ALLOW`, … via `build_flags`), and extended with `pkg-config` output for `#cgo pkg-config:` lines.
3. The official tool runs in a fresh object directory under the work dir (`b000`, `b001`, …) with `-objdir` and `-importpath`, the quoted `-ldflags`, and the C flags after `--`. The tool is `$DYIGO_CGO`, else `pkg/tool/linux_amd64/cgo` in `DYIGO_GOROOT` or `target/oracle`; a missing tool is an error naming the variable and the oracle build script. cgo and the C compiler run for every build — output is not cached.
4. The generated Go files (`_cgo_gotypes.go` plus one `<stem>.cgo1.go` per input) are returned to the loader and parsed in place of the originals; their `//line` comments keep source positions, and diagnostics are rewritten by `crates/load/src/cgo.rs:readable` so `_Ctype_int` reads as `C.int`. Exported names are harvested from `//go:cgo_export_dynamic` lines in `_cgo_gotypes.go` and become `--export-dynamic-symbol` flags for libraries loaded later.
5. The C side — `_cgo_export.c`, one `<stem>.cgo2.c` per input, and the package's own foreign files — is recorded in `Build` with per-language flags; a `.s`/`.S`/`.sx` file containing Go assembly directives (`TEXT`, `DATA`, `GLOBL`) is rejected. The driver compiles these in parallel (`Build::compile` produces one `Compile` per source, `-fPIC -m64 -pthread` plus package flags) and links with `CC`, or `CXX` if any source is C++ (`Build::cxx`, `linker`).
6. At run time, a call to C goes through `runtime.cgocall`: the scheduler is told the goroutine enters a system call (sysmon may hand the P to another thread, and a collection scans the Go part of the stack without waiting), then `rt_asmcgocall` switches to `g0` and calls the wrapper, whose result is `errno` for the two-value form. A callback from C enters through `crosscall2`, switching back to the goroutine below the frames that called C and leaving the system call, with the goroutine locked to the thread meanwhile. See [13.2 Runtime and Overlay cgo Support](13-cgo-and-the-C-ABI/13.2-Runtime-and-Overlay-cgo-Support.md).

## Shared data types

Two records carry cgo state between the loader and the driver, both in `crates/load/src/cgo.rs`.

`crates/load/src/cgo.rs:Cgo` — where the tool is and where its output goes. The work directory is created when first needed; each package gets a numbered subdirectory of it.

```rust
/// Where to find cgo, and a directory for its output, created when it is needed.
#[derive(Clone)]
pub struct Cgo {
    pub tool: PathBuf,
    pub work: PathBuf,
}
```

`crates/load/src/cgo.rs:Build` — what there is to compile and link for a package besides its Go files: the cgo output directory (also where objects land), the package directory (for `-I`), the sources with their languages, compiler arguments indexed by language (`Lang::C`, `Lang::Cxx`, `Lang::Fortran` — Objective-C and assembly compile as C), prebuilt `.syso` objects, linker flags, and the C names of exported Go functions. A `Build` with only `objects` is what a package with `.syso` files but no cgo gets (`Build::of_objects`).

```rust
/// What there is to compile and link for a package besides its Go files.
#[derive(Default)]
pub struct Build {
    /// Output directory of cgo, for objects as well.
    dir: PathBuf,
    package_dir: PathBuf,
    sources: Vec<(PathBuf, Lang)>,
    /// Arguments of the compilers, as indexed by `Lang`.
    flags: [Vec<String>; 3],
    /// Object files that belong to the package (.syso).
    pub objects: Vec<PathBuf>,
    pub ldflags: Vec<String>,
    /// C names of exported Go functions.
    pub exports: Vec<String>,
}
```

`crates/load/src/cgo.rs:Compile` — one compiler invocation the driver runs, possibly in parallel with others; `run` returns the warnings on success and the compiler's stderr as the error otherwise.

```rust
/// The run of a compiler.
#[derive(Clone)]
pub struct Compile {
    command: Vec<String>,
    dir: PathBuf,
    pub out: PathBuf,
}
```

## Key design decisions

- **The official `cmd/cgo` is used unchanged (D9).** Generated wrappers unpack argument structs in C, so dyigo never implements C's calling convention; the loader's job is reduced to reproducing `cmd/go`'s orchestration — `#cgo` lines, flag security tables, `pkg-config`, environment variables (`CC`, `CXX`, `FC`, `PKG_CONFIG`, `CGO_CFLAGS`, …) with their `cmd/go` meanings.
- **External linking always.** Programs using cgo link with the C compiler, so `-dynimport` and internal linking do not exist; `cgo_import_dynamic` is correspondingly inert, and `cgo_ldflag` directives are ignored because the loader already knows the flags it passed to the tool. `cgo_import_static` variables are external globals with exactly the symbol's name, and `cgo_export_static` makes a function reachable.
- **`//go:cgo_unsafe_args` frames are one C struct.** Such a function takes the address of its first parameter (or result) and treats parameters and results as one contiguous struct; codegen gives it a single zeroed frame `{params, padding to 8, results}` with C layout and reads results back from it. Go pointers in the frame stay alive because it is on the stack.
- **C runs on `g0`, callbacks run on the goroutine.** `cgocall` enters a system call for scheduler purposes before switching stacks; `crosscall2` switches back below the C-calling frames, so the goroutine can block and call C again, locked to the thread meanwhile. Tracebacks therefore show Go frames on both sides and no C frames. Panics pass through C frames without running anything there, as in gc, with the M's state restored before an outer deferred function runs.
- **C-created threads are first-class.** They get an M with an extra goroutine in their first callback (`needm`), bound until a thread-specific-data destructor calls `dropm`; callbacks wait until packages are initialized. With cgo present, a program with no runnable goroutines is not reported deadlocked, because C threads may call Go — same as the oracle.
- **Pointer checking is the official code, with a conservative heap.** `cgoCheckPointer`/`cgoCheckResult` are unmodified, but the heap does not know object types, so for `unsafe.Pointer` arguments every word of the object whose value looks like a Go pointer counts, even if it is a `uintptr`.
- **Bootstrapping is explicit.** Until dyigo can compile `cmd/cgo` itself (M7), the tool comes from the official toolchain built by `make.bash` on a copy of `reference/go`; the same toolchain is the test oracle. Later work (M7) compiles `src/runtime/cgo/*.c`/`*.S` unchanged from the official tree, adds library modes (`-buildmode=c-archive`/`c-shared` entry and signal rules), cgo in the standard library (`net`, `os/user`), and SWIG.

Sources:
- `crates/load/src/cgo.rs`
- `design/05-cgo-abi.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
