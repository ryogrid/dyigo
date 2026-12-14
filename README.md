# dyigo

A compiler for Go **1.27.4** written in Rust, generating code through LLVM, with
a Rust port of the Go runtime. It is derived from the official Go distribution,
which is included as the submodule `reference/go` and serves as the reference
for all behaviour. The only target is x86-64 Linux.

**Status: programs using the standard library work; the collector is still a
prototype.** The complete Go 1.27 language compiles, and the official standard
library is compiled from its sources: `fmt`, `os`, `reflect`, `encoding/json`, `net` and
others pass nearly all of their own tests. cgo works in both directions. Inlining and
escape analysis follow gc, so programs allocate as much as there. The scheduler is a port of
the official one. Still missing is the real collector: at present collections stop the world.
Numbers and plans are in [TODO.md](TODO.md), the
design is in [design/](design/README.md).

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
`target/release` that is itself about a fifth faster.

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

## Licence

BSD-style, as Go itself: see [LICENSE](LICENSE) and [NOTICE](NOTICE). This project
is not affiliated with or endorsed by Google or the Go project.
