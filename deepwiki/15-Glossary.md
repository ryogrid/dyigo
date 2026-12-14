# Glossary

<details>
<summary>Relevant source files</summary>

- [`README.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/README.md)
- [`design/00-overview.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/00-overview.md)
- [`design/01-architecture.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/01-architecture.md)

</details>

dyigo is a compiler for Go 1.27.4 written in Rust, generating code through
LLVM, with a Rust port of the Go runtime, targeting only x86-64 Linux
(`README.md:3`). It is derived from the official Go distribution, which is
included as the `reference/go` submodule and serves as the reference for all
behaviour. The project's purpose is binaries that run faster than those of
the official compiler, through LLVM and through optimisations gc leaves out
to keep its compile times short, accepting longer compile times unless they
are extreme (`design/00-overview.md:5`). This page defines the terms the
rest of the wiki uses, as `README.md` and the first two design documents
use them. Where a term names a component, the crate or file is given so the
reader can go from word to code.

## Responsibilities

This page is a reference, not a component. It collects:

- Names for the two compilers and the reference tree (dyigo, gc, the
  oracle, `reference/go`).
- The pipeline vocabulary: crates, TIR, lowering, inlining, escape
  analysis, emit, export data.
- Runtime vocabulary: the engine, `dyigo-rt`, overlay, conservative
  scanning, cooperative polls.
- Testing vocabulary: ratchet, not applicable, unsupported.
- The decision and risk identifiers (D1–D11, R1–R11) and milestone labels
  (M1–M8) used across the design documents.

## Processing flow

The terms below follow the compilation pipeline of
`design/01-architecture.md:5`: source files pass through syntax, type
checking, gc checks, lowering to TIR, inlining, escape analysis, and LLVM
emission, and are linked with the Rust runtime.

```mermaid
flowchart TD
    SRC[".go files"]
    SYN["dyigo-syntax: AST with positions"]
    T2["dyigo-types2: types, objects, recorded facts"]
    GCC["dyigo-gccheck: directives, size limits"]
    LOW["dyigo-lower: monomorphisation, order"]
    TIR["TIR: concrete interned types"]
    INL["dyigo-inline: inlining, devirtualisation"]
    ESC["dyigo-escape: stack or heap"]
    EMIT["dyigo-emit: textual LLVM IR"]
    LLVM["dyigo-llvm: parse, verify, optimise, emit .o"]
    LINK["cc + lld with libdyigo_rt.a"]
    EXE["executable"]
    SRC --> SYN --> T2 --> GCC --> LOW --> TIR
    TIR --> INL --> ESC --> EMIT --> LLVM --> LINK --> EXE
```

## Key files

| File | Role |
| --- | --- |
| `README.md` | Status, building, testing, licence; the project's own one-page summary |
| `design/00-overview.md` | Purpose, goals, non-goals, decision log D1–D11, risk register R1–R11 |
| `design/01-architecture.md` | Pipeline, crate table with oracles, IRs, units of compilation, driver |

## Terms

### The two compilers and the reference

- **dyigo** — this compiler: Rust implementation, LLVM code generation,
  Rust runtime, `linux/amd64` only. The complete Go 1.27 language compiles
  and the official standard library is compiled from its sources; cgo works
  in both directions; the collector is still a prototype and collections
  currently stop the world (`README.md:8`).
- **gc** — the official Go compiler (`cmd/compile`). The behavioural
  baseline: dyigo must accept and reject the same programs as go1.27.4 with
  the same run-time behaviour, where `doc/go_spec.html` plus `cmd/compile`
  define "same" (`design/00-overview.md:16`).
- **The oracle** — the official Go distribution used as ground truth. Each
  crate in `design/01-architecture.md:20` names its oracle (for example
  `crates/types2` ports `types2` and `go/constant`; `crates/rt` ports
  `src/runtime`). Code comments cite the oracle file a function ports.
- **`reference/go`** — the pinned submodule containing the official tree:
  source of the standard library dyigo compiles, of the official tests, and
  of the oracle toolchain built for comparisons. Behaviour questions are
  answered from this tree, not from an installed Go.
- **Overlay** — the small set of replacement files dyigo substitutes into
  the official standard library sources when compiling them (decision D3:
  official source plus a small overlay, so behaviour is official by
  construction). See [12 Standard Library Overlay (Go Side)](12-Standard-Library-Overlay-Go-Side.md).
- **goopg** — a PostgreSQL clone in Go (about 280 packages with
  dependencies), the first large program dyigo must compile and measure;
  what it needs goes first (`design/00-overview.md:9`).

### Pipeline and crates

- **TIR** — the typed intermediate representation (`crates/tir`) between
  the checker and code generation. It is monomorphic: types are concrete
  and interned, implicit conversions are explicit. Expressions only read
  memory, allocate, or panic; calls and other side effects are statements,
  hoisted into temporaries in source order during lowering so evaluation
  order is fixed before LLVM sees the program
  (`design/01-architecture.md:42`). See
  [7 TIR: The Typed Intermediate Representation](7-TIR-The-Typed-Intermediate-Representation.md).
- **Lowering** — translation from checked syntax to TIR (`crates/lower`,
  oracle `noder`, `walk`, `rangefunc`, `staticinit`), including
  monomorphisation, range-over-func, package initialisation, and static
  initialisation. See [8 Lowering to TIR](8-Lowering-to-TIR.md).
- **Monomorphisation** — generics are compiled by full instantiation per
  concrete type (decision D7), not by GC-shape stenciling with
  dictionaries. Instantiations are emitted in the module that uses them as
  `linkonce_odr`. The type checker already rejects infinite instantiation.
- **types2** — the official type checker design, ported file by file in
  `crates/types2` (decision D10: same acceptance, same error text, because
  `errorcheck` tests compare text). See
  [5 Type Checker (types2 Port)](5-Type-Checker-types2-Port.md).
- **gccheck** — checks gc performs outside types2 (`crates/gccheck`):
  directives, linknames, size limits; oracles `noder`, `types/size.go`,
  `ssagen/pgen.go`. See [6 gc Checks Outside types2](6-gc-Checks-Outside-types2.md).
- **Inlining / devirtualisation** — `crates/inline` inlines before escape
  analysis and turns interface method calls into static calls where the
  concrete type is known. Inlining and escape analysis follow gc, so
  programs allocate as much as there (`README.md:11`). See
  [9 Inlining and Escape Analysis](9-Inlining-and-Escape-Analysis.md).
- **Escape analysis** — `crates/escape` decides stack versus heap for each
  allocation, following gc's decisions.
- **Emit** — `crates/emit` turns TIR into textual LLVM IR, including type
  descriptors and layouts (oracles `reflectdata`, `ssagen`). Every store of
  generated code goes through one function in emit, where write barriers
  are added. Decision D1: textual IR, parsed, optimised, and emitted
  in-process through a small FFI to `libLLVM`'s C API; only the shared
  library is needed, no development headers. See
  [10 LLVM Code Generation](10-LLVM-Code-Generation.md).
- **`crates/llvm`** — the FFI to libLLVM; nothing else calls LLVM. The
  supported version is pinned (18) to contain version drift (risk R7).
- **Type descriptors** — run-time type metadata following `internal/abi`
  layouts exactly (decision D4), so `reflect` and `internal/runtime/maps`
  compile unmodified.
- **Static initialisation** — constant composite literals become LLVM
  globals instead of start-up code (as in gc's `staticinit`); without it,
  `unicode`'s tables alone would be thousands of allocations at start-up.
- **Unit of compilation** — one LLVM module per package. Generic
  instantiations and unnamed type descriptors are `linkonce_odr` in the
  using module.
- **Export data** — what separate compilation needs beyond declarations,
  because instantiation happens in the importing package: types and
  objects, constant values, TIR bodies of generic and inlinable functions,
  escape summaries, and initialisation order. It is what `-importcfg`
  refers to when `cmd/go` drives dyigo.
- **Object cache** — the planned content-addressed cache keying a package's
  object by hashes of its sources, its dependencies' hashes, the flags,
  and the compiler version (risk R5, whole-program build times).
- **Driver** — the `dyigo` command (`crates/driver`): `build`, `run`,
  `test`, `emit-llvm`. It resolves imports itself at first; at M7 dyigo
  compiles the official `cmd/go`, which then drives it through the normal
  compile/link tool interface (`-V=full`, `-importcfg`, `-buildid`,
  `-symabis`, `-pack`, embed configuration), so module handling is never
  reimplemented. See [2 Driver and Build Pipeline](2-Driver-and-Build-Pipeline.md).

### Runtime

- **Engine** — the run-time system: goroutine scheduler (a Rust port of
  the official `src/runtime`), allocator, and garbage collector. Goal 4
  splits it: scheduler ported, allocator and collector dyigo's own.
- **`dyigo-rt`** — the runtime as a Rust static library (`libdyigo_rt.a`,
  `crates/rt`) linked into each program (decision D2). The compiler crates
  never depend on `rt`; shared facts (runtime function signatures,
  descriptor layouts) are few and covered by tests. See
  [11 Runtime (dyigo-rt)](11-Runtime-dyigo-rt.md).
- **Non-moving stacks** — goroutine stacks do not move (decision D5): each
  is a contiguous, lazily committed reservation, and generated code checks
  for overflow on function entry. LLVM cannot supply the precise maps
  copying needs; the entry check doubles as a preemption poll.
- **Conservative scanning** — stacks and registers are scanned
  conservatively, the heap precisely (decision D6). Interior pointers are
  recognised; the residual risk is LLVM keeping only a derived pointer
  outside its object (risk R1), and conservative roots retaining garbage
  (risk R2).
- **Cooperative polls** — preemption happens at function entry and loop
  back-edges; signals only request a poll, because asynchronous preemption
  is unsafe in LLVM code (risk R9). `g` and the stack guard are accessed by
  single instructions with the segment register, since LLVM caches
  thread-local addresses across thread-switching calls (risk R10).
- **Defer records / callee handshake** — panics unwind through defer
  records and a `returns_twice` checkpoint in functions that defer;
  `recover` is authorised by an explicit callee handshake rather than
  return-address identification, which tail calls and thunks would break
  (decision D8). No cost in functions without defer.
- **Linkname** — `//go:linkname`, the mechanism by which the standard
  library reaches into `runtime` (hundreds of them, risk R8). A missing
  function is a build error that names it.
- **ABIInternal / Plan 9 assembly / pclntab** — gc's internal ABI, its
  assembly language, and its program-counter line table format.
  Compatibility with these is an explicit non-goal; user packages
  containing Go assembly are unsupported until a decision in M8. The C ABI
  at the cgo boundary, by contrast, must match exactly (goal 2), which is
  why cgo reuses the official `cmd/cgo` generator (D9) and the official
  `src/runtime/cgo` C and GNU assembly files unchanged (D11). See
  [13 cgo and the C ABI](13-cgo-and-the-C-ABI.md).

### Target and levels

- **`GOAMD64` levels** — generated code requires, by default, a Zen 3
  (Ryzen 7 5700X) class processor: x86-64-v3 (AVX2, BMI1/2, FMA, LZCNT,
  MOVBE) with AES, PCLMULQDQ, VAES, VPCLMULQDQ, SHA, and ADX, scheduled for
  Zen 3; AVX-512 is not assumed. `GOAMD64=v1` to `v4` selects another
  level, as with gc (whose default is v1). A program started on an older
  processor must say so and exit.
- **Milestones (M1–M8)** — schedule labels used in the design documents.
  Every milestone ends with a compiler that runs real programs, measured
  by the official tests (goal 5). Examples from the sources: M3 brings the
  standard library and the object cache, M6 the collector, M7 compiling
  `cmd/go`, M8 the decision on user Go assembly.

### Testing

- **Ratchet** — a checked-in list of tests that must pass
  (`tests/expected-pass.txt` for the official test tree,
  `tests/expected-std.txt` for library packages). A listed test that stops
  passing fails the run; newly passing tests are added by the commit that
  makes them pass. See
  [14 Testing, Tools and Auxiliary Crates](14-Testing-Tools-and-Auxiliary-Crates.md).
- **Not applicable (NA)** — a test that is not meaningful for a compiler
  other than gc, such as `asmcheck` tests and tests matching gc-specific
  optimisation diagnostics (`-m`, `-d=...`). Recorded as NA with a reason,
  never as passes.
- **Unsupported** — the compiler or the test runner itself says it lacks
  something. Counted separately from failure, and not as a pass.
- **Differential tests** — programs in `tests/diff/` whose expected exit
  status and output are recorded from the official toolchain and compared
  against dyigo's.

### Decisions and risks

- **D1–D11** — the decision log in `design/00-overview.md:46`: textual LLVM
  IR via libLLVM FFI (D1), Rust static-library runtime (D2), official
  stdlib source plus overlay (D3), `internal/abi` descriptor layouts (D4),
  non-moving stacks (D5), conservative stack scanning (D6), full
  monomorphisation (D7), defer-record unwinding with callee handshake
  (D8), reuse of `cmd/cgo` (D9), types2 port (D10), reuse of official
  runtime/cgo C and assembly (D11). Each entry records the reason and the
  rejected alternative.
- **R1–R11** — the risk register in `design/00-overview.md:62`, each with
  impact and mitigation: derived pointers missed by conservative scanning
  (R1), retained garbage (R2), nil dereference as LLVM UB (R3), data races
  as LLVM UB (R4), whole-program build times (R5), engine port size (R6,
  closed), libLLVM drift (R7), linkname long tail (R8), asynchronous
  preemption (R9), cached TLS addresses (R10), stack reservation address
  space (R11).

## Edge cases and invariants

- The only target is `linux/amd64`; code may rely on x86-64 assembly, its
  memory model, 64-bit words, and Linux system calls without an
  abstraction layer. Other architectures, other systems, the race
  detector, and `-buildmode=plugin` are non-goals.
- Building needs Rust, a C compiler, `lld`, and the LLVM 18 shared library
  (no development files); `DYIGO_LLVM_LIB` locates it if unusual, and
  `DYIGO_CGO` names the cgo tool if the oracle build is not used.
- Third-party Rust crates are used freely in the compiler when they
  shorten the schedule, but inside `rt` the bar is higher: a crate must not
  allocate, spawn threads, or use TLS behind the runtime's back
  (`design/01-architecture.md:86`).
- Status terms in `README.md` are deliberately plain: "the collector is
  still a prototype" means collections stop the world today, whatever the
  design documents plan for M6.

Sources:
- `README.md`
- `design/00-overview.md`
- `design/01-architecture.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
