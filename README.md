# dyigo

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
- **Missing:** CPU profiles and execution traces of the compiled programs, and assembly files (`.s`) of Go
  packages, for which variants in Go or Rust are used.

The state in detail and the plans are in [TODO.md](TODO.md), the design is in [design/](design/README.md).

## Speed

The first large program is goopg, a clone of PostgreSQL in Go. Compared with go1.27.4 on the same machine (16 threads;
commit 353439e):

| | go1.27.4 | dyigo |
|---|---|---|
| TPC-H at scale factor 1, 22 queries, elapsed time, geometric mean | 1.00 | **0.84** |
| CPU time of the server for these | 264 s | 192 s |
| `pgbench -S` with 100 clients, CPU time per transaction | 300 us | 283 us |
| The same, transactions per second | 47,200 | 50,100 |
| Building the program without a cache | 42 s | 101 s |
| Size of the program | 61 MB | 82 MB |

By default, programs need an x86-64-v3 processor with the instructions for AES, SHA and carry-less multiplication, such as
AMD Zen 3. `-march=v1` to `v4`, or `GOAMD64`, choose another level.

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
`tools/build-oracle.sh` builds (with an installed Go), or which `DYIGO_CGO` names.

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
