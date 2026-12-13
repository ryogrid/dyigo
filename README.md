# dyigo

A compiler for Go **1.27.4** written in Rust, generating code through LLVM, with
a Rust port of the Go runtime. It is derived from the official Go distribution,
which is included as the submodule `reference/go` and serves as the reference
for all behaviour. The only target is x86-64 Linux.

**Status: prototype.** It compiles single-package programs that import nothing:
no standard library, generics, complex numbers or range-over-func yet. Unsupported
features are reported at compile time, but some invalid programs are still accepted. Progress is in
[TODO.md](TODO.md), the design in [design/](design/README.md).

## Building

Requirements: Rust, a C compiler, `lld`, and the LLVM 18 *shared library* (package
`libllvm18`; no development files). Set `DYIGO_LLVM_LIB` if it is in an unusual place.

    git submodule update --init
    cargo build
    target/debug/dyigo run hello.go
    target/debug/dyigo build -o hello hello.go
    target/debug/dyigo emit-llvm hello.go

## Testing

    cargo build && cargo test --workspace
    target/debug/dyigo-testdir --ratchet tests/expected-pass.txt

The second command runs the official tests in `reference/go/test`.
`tools/build-oracle.sh` builds the official toolchain for comparisons, and
`tools/record-diff.sh` uses it to record the expected results of `tests/diff`.

## Licence

BSD-style, as Go itself: see [LICENSE](LICENSE) and [NOTICE](NOTICE). This project
is not affiliated with or endorsed by Google or the Go project.
