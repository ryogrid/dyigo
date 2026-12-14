# dyigo

A compiler for Go **1.27.4** written in Rust, generating code through LLVM, with
a Rust port of the Go runtime. It is derived from the official Go distribution,
which is included as the submodule `reference/go` and serves as the reference
for all behaviour. The only target is x86-64 Linux.

**Status: the language is complete, the library is not.** Everything in the Go 1.27
language compiles, including generics, generic methods and range-over-func, and
programs may consist of several packages. Importing the standard library is not
possible yet except for `unsafe`; `dyigo check` does type check such programs. The
runtime is a prototype: one kernel thread per goroutine and a simple
stop-the-world collector. Progress is in [TODO.md](TODO.md), the design in
[design/](design/README.md).

## Building

Requirements: Rust, a C compiler, `lld`, and the LLVM 18 *shared library* (package
`libllvm18`; no development files). Set `DYIGO_LLVM_LIB` if it is in an unusual place.

    git submodule update --init
    cargo build
    target/debug/dyigo run hello.go
    target/debug/dyigo run ./directory
    target/debug/dyigo build -o hello hello.go
    target/debug/dyigo emit-llvm hello.go

Programs may contain `import "C"`. That needs the tool `cgo` of go1.27.4, which
`tools/build-oracle.sh` builds (with an installed Go), or which `DYIGO_CGO` names.

## Testing

    cargo build && cargo test --workspace
    target/debug/dyigo-testdir --ratchet tests/expected-pass.txt

    target/debug/dyigo-testdir --typesdata

The last two commands run the official tests in `reference/go/test` and the test data
of the official type checker.
`tools/build-oracle.sh` builds the official toolchain for comparisons, and
`tools/record-diff.sh` uses it to record the expected results of `tests/diff`.

## Licence

BSD-style, as Go itself: see [LICENSE](LICENSE) and [NOTICE](NOTICE). This project
is not affiliated with or endorsed by Google or the Go project.
