# 01. Architecture

## Pipeline

```
.go files
   | dyigo-syntax    scanner, parser                -> AST with positions
   | dyigo-types     constants, checker, inference  -> types, objects, recorded facts
   | dyigo-codegen   lowering                       -> textual LLVM IR
   | dyigo-llvm      parse, verify, optimise, emit  -> .o
   | cc + lld        with libdyigo_rt.a             -> executable
```

## Crates

| Crate | Responsibility | Oracle |
|---|---|---|
| `crates/syntax` | Tokens, AST, parser, syntax errors | `cmd/compile/internal/syntax` |
| `crates/types` | Constants, types, universe, checker | `types2`, `go/constant` |
| `crates/codegen` | Lowering, type descriptors, layouts | `noder`, `walk`, `escape`, `reflectdata`, `ssagen` |
| `crates/llvm` | FFI to libLLVM; nothing else calls LLVM | - |
| `crates/rt` | The runtime, built as a static library | `src/runtime`, `internal/runtime/*` |
| `crates/driver` | `dyigo` command: package loading, build, link | `cmd/go`, `cmd/link` |
| `crates/testdir` | Runs the official tests | `cmd/internal/testdir` |

The compiler crates never depend on `rt`. Facts they share (runtime function
signatures, descriptor layouts) are few and covered by tests.

## Intermediate representations

The prototype lowers the checked AST straight to LLVM IR, with one function
(`store`) through which every pointer store passes, so that write barriers can
be added in a single place.

At M2 a typed IR (**TIR**) goes between the checker and codegen. It is a tree of
statements and expressions in which types are concrete, implicit conversions and
dereferences are explicit, and evaluation order is fixed by temporaries. The
passes that need whole-function reasoning work on TIR: escape analysis,
range-over-func, devirtualisation, package initialisation and **static
initialisation** (constant composite literals become LLVM globals instead of
code, as in `cmd/compile/internal/staticinit`; without it `unicode`'s tables alone
would be thousands of allocations at start-up). It is introduced
before the language surface widens because each feature lowered directly from
the AST would otherwise be written twice.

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
threads or use TLS behind our back.
