# Overview
<details>
<summary>Relevant source files</summary>

- [`Cargo.toml`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/Cargo.toml)
- [`README.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/README.md)
- [`TODO.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/TODO.md)
- [`design/00-overview.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/00-overview.md)
- [`design/01-architecture.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/01-architecture.md)

</details>

dyigo is a compiler for Go 1.27.4 written in Rust. It generates code through
LLVM and links every program against a Rust port of the Go runtime. It is
derived from the official Go distribution, which is included as the submodule
`reference/go` and serves as the reference (the "oracle") for all behaviour;
the standard library is compiled from the official sources with a small
overlay, rather than reimplemented. The only target is x86-64 Linux
(`linux/amd64`), and generated code by default requires a Zen 3-class
processor (x86-64-v3 plus AES, PCLMULQDQ, VAES, VPCLMULQDQ, SHA and ADX),
selectable down or up with `GOAMD64=v1` to `v4`.

The stated purpose (`design/00-overview.md`) is binaries that run faster than
those of the official compiler (gc), by using LLVM and optimisations gc omits
to keep its own compile times short; longer compile times are accepted unless
extreme. The first large program used to drive and measure the work is goopg,
a PostgreSQL clone in Go of about 280 packages. Per `README.md`, the current
status is that programs using the standard library work — `fmt`, `os`,
`reflect`, `encoding/json`, `net` and others pass nearly all of their own
tests — cgo works in both directions, inlining and escape analysis follow gc,
and the scheduler is a port of the official one; the collector is still a
prototype whose collections stop the world. `TODO.md` records the measured
state: of the official `test/**` recipes, 2418 pass, 6 fail, 10 are
unsupported and 300 are not applicable or skipped, and 5139 top-level standard
library tests pass against 21 failures.

## Components

- [2 Driver and Build Pipeline](2-Driver-and-Build-Pipeline.md) — the `dyigo` command: package loading orchestration, checking, object cache, parallel LLVM compilation and linking.
- [3 Package Loading](3-Package-Loading.md) — finding and parsing the packages of a program and everything they import, including modules, build constraints and the standard library overlay.
- [4 Syntax Frontend](4-Syntax-Frontend.md) — scanner, parser and AST, a port of `cmd/compile/internal/syntax`.
- [5 Type Checker (types2 Port)](5-Type-Checker-types2-Port.md) — constants, types, universe and checker, one module per file of the oracle `types2`.
- [6 gc Checks Outside types2](6-gc-Checks-Outside-types2.md) — directives, linknames and size limits that gc enforces outside the type checker.
- [7 TIR: The Typed Intermediate Representation](7-TIR-The-Typed-Intermediate-Representation.md) — concrete interned types and the typed IR between checker and code generation.
- [8 Lowering to TIR](8-Lowering-to-TIR.md) — checked syntax to TIR: monomorphisation, evaluation order, range-over-func, static initialisation.
- [9 Inlining and Escape Analysis](9-Inlining-and-Escape-Analysis.md) — inlining and devirtualisation before escape analysis decides stack versus heap.
- [10 LLVM Code Generation](10-LLVM-Code-Generation.md) — TIR to textual LLVM IR, type descriptors and layouts, and the FFI to `libLLVM`.
- [11 Runtime (dyigo-rt)](11-Runtime-dyigo-rt.md) — the Rust static library linked into each program: scheduler, allocator, collector.
- [12 Standard Library Overlay (Go Side)](12-Standard-Library-Overlay-Go-Side.md) — the replacement Go files that adapt the official standard library to dyigo.
- [13 cgo and the C ABI](13-cgo-and-the-C-ABI.md) — reusing the official `cmd/cgo` generator so the C ABI is identical in both directions.
- [14 Testing, Tools and Auxiliary Crates](14-Testing-Tools-and-Auxiliary-Crates.md) — the official-test runner, oracle tooling and small support crates.
- [15 Glossary](15-Glossary.md) — terms used across the wiki, such as oracle, TIR and overlay.

## Subsystem diagram

```mermaid
flowchart TD
    SRC[".go files"] --> LOAD["crates/load: packages and imports"]
    LOAD --> SYN["crates/syntax: scanner and parser, AST"]
    SYN --> TC["crates/types2: checker and inference"]
    TC --> GC["crates/gccheck: directives and size limits"]
    GC --> LOW["crates/lower: monomorphisation and order"]
    LOW --> TIR["crates/tir: typed IR"]
    TIR --> INL["crates/inline: inlining, devirtualisation"]
    INL --> ESC["crates/escape: stack or heap"]
    ESC --> EMIT["crates/emit: textual LLVM IR"]
    EMIT --> LLVM["crates/llvm: parse, optimise, emit .o"]
    LLVM --> LINK["cc plus lld, with libdyigo_rt.a"]
    RT["crates/rt: scheduler, allocator, GC"] --> LINK
    LINK --> EXE["executable"]
    DRV["crates/driver: dyigo command"] --> LOAD
    DRV --> LINK
```

## Data flow

1. The user runs `dyigo build`, `run`, `test` or `emit-llvm` on Go files or a
   directory (`README.md`); `crates/driver` resolves imports from the standard
   library sources and a single module directory itself.
2. `crates/load` finds and parses every package the program imports, applying
   build constraints and the standard library overlay; packages that import
   `"C"` are processed by the official `cmd/cgo` first.
3. `crates/syntax` produces an AST with positions; `crates/types2` checks it
   and records types, objects and facts; `crates/gccheck` adds the errors gc
   reports outside types2 (directives, linknames, size limits).
4. `crates/lower` turns checked syntax into TIR (`crates/tir`): generics are
   fully monomorphised, implicit conversions become explicit, calls are
   hoisted out of expressions into temporaries in source order, and constant
   composite literals become static data instead of start-up code.
5. `crates/inline` inlines and devirtualises over TIR, then `crates/escape`
   decides stack versus heap placement, in that order as in gc.
6. `crates/emit` writes one textual LLVM module per package (generic
   instantiations and unnamed type descriptors as `linkonce_odr`);
   `crates/llvm` parses, verifies, optimises and emits object files through a
   small FFI to `libLLVM`'s C API — it is the only crate that calls LLVM.
7. The driver links the objects with `cc` and `lld` together with
   `libdyigo_rt.a` (the `crates/rt` static library) and any C objects from
   cgo packages, producing the executable.

## Shared data types

The sources in scope for this page are the workspace manifest and the design
documents, which define no Rust types; the shared vocabulary is the crate
list itself. The workspace (`Cargo.toml`) has fifteen members, all edition
2021, version 0.1.0, with `panic = "abort"` in both profiles:

| Crate | Responsibility | Oracle |
|---|---|---|
| `crates/syntax` | Tokens, AST, parser, syntax errors | `cmd/compile/internal/syntax` |
| `crates/load` | Finding and parsing packages, build constraints | `go/build`, `cmd/go/internal/load` |
| `crates/types2` | Constants, types, universe, checker | `types2`, `go/constant` |
| `crates/gccheck` | gc checks outside types2 | `noder`, `types/size.go`, `ssagen/pgen.go` |
| `crates/tir` | Concrete interned types and the typed IR | — |
| `crates/lower` | Checked syntax to TIR | `noder`, `walk`, `rangefunc`, `staticinit` |
| `crates/inline` | Inlining before escape analysis, devirtualisation | `inline`, `devirtualize` |
| `crates/escape` | Escape analysis | `escape` |
| `crates/emit` | TIR to LLVM IR, type descriptors, layouts | `reflectdata`, `ssagen` |
| `crates/llvm` | FFI to libLLVM; nothing else calls LLVM | — |
| `crates/rt` | The runtime, built as a static library | `src/runtime`, `internal/runtime/*` |
| `crates/driver` | `dyigo` command: package loading, build, link | `cmd/go`, `cmd/link` |
| `crates/testdir` | Runs the official tests | `cmd/internal/testdir` |
| `crates/regex` | Small matcher for tests and `#cgo` flag lines | `regexp` |
| `crates/pgo` | Reading CPU profiles for profile-guided optimisation | — |

Two invariants tie the list together (`design/01-architecture.md`): the
compiler crates never depend on `rt` — facts they share with the runtime
(runtime function signatures, descriptor layouts) are few and covered by
tests — and TIR is monomorphic, so by the time code generation runs, types
are concrete and interned and evaluation order is already fixed. The
`dyigo-rt` package is also special-cased in `Cargo.toml`: even in dev builds
it is compiled at opt-level 3 with line-tables-only debug info, because it
goes into every compiled program.

## Key design decisions

The decision log in `design/00-overview.md` (D1–D11) is load-bearing for the
whole wiki:

- **Textual LLVM IR (D1).** The compiler emits LLVM IR as text, then parses,
  optimises and emits objects in-process through a small FFI to `libLLVM`'s C
  API. This needs only the LLVM 18 shared library (no development headers, no
  `llvm-config`), and every module can be dumped and read. `inkwell` was
  rejected because it needs a dev install and wraps only part of the API.
- **Runtime as a Rust static library (D2).** `dyigo-rt` keeps the scheduler
  and GC out of the language being compiled; compiling Go's own `runtime`
  package was rejected because it depends on compiler intrinsics, Plan 9
  assembly and stack maps LLVM does not provide (the allocator and collector
  are the exception, compiled from selected official files).
- **Official standard library, compiled (D3).** Behaviour is official by
  construction; the overlay replaces only what must change.
- **Type descriptors follow `internal/abi` layouts exactly (D4)**, so
  `reflect` and `internal/runtime/maps` compile unmodified.
- **Stacks do not move (D5) and roots are scanned conservatively (D6).** Each
  goroutine stack is a contiguous, lazily committed reservation; generated
  code checks for overflow on function entry, and that check doubles as a
  cooperative preemption poll. The heap itself is scanned precisely.
- **Generics by full monomorphisation (D7)**, emitted in the using module;
  this is also why separate compilation needs export data with TIR bodies of
  generic and inlinable functions.
- **Panics unwind through defer records and a `returns_twice` checkpoint
  (D8)**, with `recover` authorised by an explicit callee handshake; functions
  without `defer` pay nothing.
- **cgo reuses the official `cmd/cgo` (D9)** and the official
  `src/runtime/cgo` C and GNU assembly files unchanged (D11), so the C ABI is
  identical in both directions.
- **The type checker is a port of `types2` (D10)**, not a fresh design, so
  acceptance and error text match; `errorcheck` tests compare text.

Non-goals are equally explicit: no compatibility with Go's internal ABI
(ABIInternal, Plan 9 assembly, `.a` object files, pclntab format), no other
architecture or operating system, no race detector and no
`-buildmode=plugin`. User packages containing Go assembly are unsupported.
Every milestone is expected to end with a compiler that runs real programs,
measured by the official tests (`TODO.md` tracks milestones M0–M8 plus
optimisation and scheduler/GC rounds, with the measurements table updated as
items are ticked off).

Building requires Rust, a C compiler, `lld`, and the LLVM 18 shared library
(package `libllvm18`, no development files; `DYIGO_LLVM_LIB` overrides its
location). Programs containing `import "C"` additionally need the `cgo` tool
of go1.27.4, built by `tools/build-oracle.sh` or named by `DYIGO_CGO`.

Sources:
- `Cargo.toml`
- `README.md`
- `TODO.md`
- `design/00-overview.md`
- `design/01-architecture.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
