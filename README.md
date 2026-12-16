# dyigo (DYI — Dive, Yield, Innovate)

A compiler for Go **1.27.4** written in Rust, generating code through LLVM, with
a Rust port of the Go runtime. It is derived from the official Go distribution,
which is included as the submodule `reference/go` and serves as the reference
for all behaviour. The only target is x86-64 Linux.

The aim is programs that are **faster than those of the official compiler**, by the optimiser of LLVM and by
optimisations that the official compiler leaves out to compile quickly. Compiling may take longer in return.

## Status

- **Language:** all of Go 1.27. Of the official tests in `test/`, 2423 pass, one fails, which needs precise scanning of
  stacks, and 10 need something that is not supported yet.
- **Standard library:** compiled from the official sources, with small adaptations in `overlay/`. Nearly all of its own
  tests pass.
- **Runtime:** the scheduler is a port of the official one to Rust. Allocator and concurrent garbage collector are the official
  Go files. Stacks are scanned conservatively.
- **cgo** works in both directions, with the official calling convention between Go and C.
- **Modules:** `go.mod` with `replace`, `vendor` and the module cache. Nothing is downloaded.
- **Go assembly:** `.s` files of packages outside the standard library are assembled by gc's assembler (from the oracle
  toolchain, `tools/build-oracle.sh`) and linked through ABI0 wrappers (design/goasm); the standard library's assembly is replaced by
  Go and Rust variants.
- **Missing:** CPU profiles and execution traces of the compiled programs.

The state in detail and the plans are in [TODO.md](TODO.md), the design is in [design/](design/README.md). Every
optimisation gets a design, is reviewed before it is built, and is checked with the official tests, the tests of the library,
differential tests against go1.27.4 (`tests/diff`) under stress of the collector, and goopg.

## Speed

The first large program is goopg, a clone of PostgreSQL in Go. Compared with go1.27.4 on the same machine (16 threads;
commit f59c9f8; other jobs ran on the machine at times, so the elapsed times vary by a few per cent):

| | go1.27.4 | dyigo |
|---|---|---|
| TPC-H at scale factor 1, 22 queries, elapsed time, geometric mean, `GOGC=off` | 1.00 | **0.78** |
| The same with `GOGC=100` | 1.00 | **0.80** |
| CPU time of the server for these | 268–272 s | 184 s |
| Instructions executed by the server, 12 of the queries, geometric mean | 1.00 | 0.68 |
| `pgbench -S` with 100 clients, CPU time per transaction | 312 us | 287 us |
| The same, instructions per transaction | about 870 k | 660 k |
| The same, transactions per second (varies with the load of the machine) | 44,100 | 46,800 |
| Building the program without a cache | 28 s | 140–150 s |
| Size of the program | 61 MB | 85 MB |

Since the previous measurement (commit 353439e: TPC-H 0.84, `pgbench -S` 283 against 300 us), the optimisations at the level of
Go below were added.

By default, programs need an x86-64-v3 processor with the instructions for AES, SHA and carry-less multiplication, such as
AMD Zen 3. `-march=v1` to `v4`, or `GOAMD64`, choose another level.

## Optimisations

LLVM (`O3`, with its inliner at a threshold of 600) does the work of gc's SSA passes and more. dyigo adds what needs knowledge of Go, on
its own typed intermediate code (TIR) and in its code generator; each has a design in [design/](design/README.md):

- **Inlining on TIR** with gc's cost model and a budget of 200, also of recursive functions into others; devirtualisation of interface
  and func value calls with few possible targets; iterators of range-over-func loops are inlined, so that such loops allocate nothing.
- **Escape analysis** beyond gc's: stores through pointers, variable sizes up to 128 bytes on the stack, and variants of functions that
  put returned objects into memory of the caller.
- **Bounds checks:** loops are split into a version without checks when the indices are known to be in range; facts about lengths
  (`!range`, `nuw`) for LLVM.
- **Defers and panics:** defers without checkpoints where no recover can reach them, deferred calls made directly.
- **Calls of the runtime** described to LLVM by what they read and write; read-only package variables as constants visible to other
  modules.
- **Switches:** type switches by a jump table on the hashes of types, switches over strings by length and words.
- **Interfaces:** caches of several types per assertion, as gc; equality without interpreting type descriptors; constant literals in
  interfaces without allocation.
- **Slices and maps:** `m[k] = append(m[k], v)` with one lookup, appends to slices in memory that store only the length, first
  arrays of appends in the frame (also for spreads), `make` and `copy` without clearing, idioms of clearing.

What was examined and left out, with the reasons, is in [TODO.md](TODO.md) (sections O1 to O3) and in the surveys
[design/go-appricable-optimization-methods.md](design/go-appricable-optimization-methods.md) and
[survey/official-optimization-survey](survey/official-optimization-survey/README.md).

## Building

Requirements: Rust, a C compiler, `lld`, and the LLVM 18 *shared library* (package
`libllvm18`; no development files). Set `DYIGO_LLVM_LIB` if it is in an unusual place.

    git submodule update --init
    cargo build
    target/debug/dyigo run hello.go
    target/debug/dyigo run ./directory
    target/debug/dyigo build -o hello hello.go
    target/debug/dyigo emit-llvm hello.go

For use rather than development, `cargo build --release` gives a compiler in
`target/release` that is itself about a fifth faster. It needs the library `libdyigo_rt.a` next to it, and this source tree.
`-O0` compiles without optimisation; `dyigo` alone lists all commands and flags.

Programs may contain `import "C"`. That needs the tool `cgo` of go1.27.4, which
`tools/build-oracle.sh` builds (with an installed Go), or which `DYIGO_CGO` names. As with gc, `net` and `os/user` then use
libc's resolver and user lookups; `CGO_ENABLED=0` or the tags `netgo` and `osusergo` select their Go implementations.

## Testing

    cargo build && cargo test --workspace
    target/debug/dyigo-testdir --ratchet tests/expected-pass.txt
    target/debug/dyigo-testdir --typesdata
    target/debug/dyigo test -short strings fmt encoding/json

The last three commands run the official tests in `reference/go/test`, the test data of
the official type checker, and the tests of library packages.
`tools/build-oracle.sh` builds the official toolchain for comparisons, and
`tools/record-diff.sh` uses it to record the expected results of `tests/diff`.
`tests/gc/run.sh` tests the write barriers under stress, and [tools/tpch](tools/tpch/README) has the scripts for the
measurements above.

## Licence

BSD-style, as Go itself: see [LICENSE](LICENSE) and [NOTICE](NOTICE). This project
is not affiliated with or endorsed by Google or the Go project.
