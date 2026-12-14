# 01. Architecture

## Pipeline

```
.go files
   | dyigo-syntax    scanner, parser                -> AST with positions
   | dyigo-types2    checker, inference             -> types, objects, recorded facts
   | dyigo-gccheck   directives, size limits        -> errors only
   | dyigo-lower     monomorphisation, order        -> TIR
   | dyigo-inline    inlining, devirtualisation     -> TIR
   | dyigo-escape    stack or heap                  -> TIR
   | dyigo-emit      code generation                -> textual LLVM IR
   | dyigo-llvm      parse, verify, optimise, emit  -> .o
   | cc + lld        with libdyigo_rt.a, C objects  -> executable
```

## Crates

| Crate | Responsibility | Oracle |
|---|---|---|
| `crates/syntax` | Tokens, AST, parser, syntax errors | `cmd/compile/internal/syntax` |
| `crates/load` | Finding and parsing packages, build constraints | `go/build`, `cmd/go/internal/load` |
| `crates/types2` | Constants, types, universe, checker; one module per file of the oracle | `types2`, `go/constant` |
| `crates/gccheck` | Checks of gc outside types2: directives, linknames, size limits | `noder`, `types/size.go`, `ssagen/pgen.go` |
| `crates/tir` | Concrete interned types and the typed IR | - |
| `crates/lower` | Checked syntax to TIR | `noder`, `walk`, `rangefunc`, `staticinit` |
| `crates/inline` | Inlining before the escape analysis, static calls of interface methods | `inline`, `devirtualize` |
| `crates/escape` | Escape analysis | `escape` |
| `crates/emit` | TIR to LLVM IR, type descriptors, layouts | `reflectdata`, `ssagen` |
| `crates/llvm` | FFI to libLLVM; nothing else calls LLVM | - |
| `crates/rt` | The runtime, built as a static library | `src/runtime`, `internal/runtime/*` |
| `crates/driver` | `dyigo` command: package loading, build, link | `cmd/go`, `cmd/link` |
| `crates/testdir` | Runs the official tests | `cmd/internal/testdir` |
| `crates/regex` | Small matcher for the tests and for the flags of `#cgo` lines | `regexp` |

The compiler crates never depend on `rt`. Facts they share (runtime function
signatures, descriptor layouts) are few and covered by tests.

## Intermediate representations

**TIR** (`crates/tir`) sits between the checker and code generation. It is
monomorphic: types are concrete and interned, implicit conversions are explicit.
Expressions only read memory, allocate or panic; calls and everything else with
side effects are statements. The lowering hoists calls out of expressions into
temporaries in source order, as gc's `order` pass does, so the order of
evaluation is fixed before LLVM sees the program.

The lowering also does range-over-func, package initialisation and **static
initialisation** (constant composite literals become LLVM globals instead of
code, as in `cmd/compile/internal/staticinit`; without it `unicode`'s tables alone
would be thousands of allocations at start-up). Inlining and escape analysis are passes over
TIR, see [03](03-codegen.md).

Every store of generated code goes through one function in `emit`, where write
barriers will be added.

## Units of compilation

One LLVM module per package. Instantiations of generic code are emitted in the
module that uses them as `linkonce_odr`, as are type descriptors of unnamed
types. Until the object cache exists (M3) the driver compiles the whole program
in one process; afterwards a package's object is keyed by a hash of its sources,
its dependencies' hashes, the flags and the compiler version.

### Export data

Separate compilation needs more than declarations, because instantiation happens
in the importing package (D7). The export file of a package contains types and
objects, constant values, **TIR bodies of generic and inlinable functions**,
escape summaries and the initialisation order. It is designed together with the
object cache, and is what `-importcfg` refers to when `cmd/go` drives dyigo.

## Driver

`dyigo build|run|test|emit-llvm`. It initially resolves imports from
`reference/go/src` and a single module directory itself. At M7 dyigo compiles
the official `cmd/go`, which then drives it through the normal `compile`/`link`
tool interface, so module handling is never reimplemented. That interface is work
of its own: `-V=full` version stamps, `-importcfg`, `-buildid`, `-symabis`,
`-pack`, embed configuration, and the files read by `vet`
(`cmd/go/internal/work/gc.go`, `buildid.go`).

## Third-party crates

Used freely when they shorten the schedule: `num-bigint`/`num-rational` for
constants, `libc` in the runtime, `rayon` for parallel codegen, `regex` in
the test runner. Inside `rt` the bar is higher: a crate must not allocate, spawn
threads or use TLS behind our back. `gimli` and `addr2line` do allocate, so they are
only used where `malloc` is allowed (`symtab.rs`).
