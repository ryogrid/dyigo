# 06. Standard library

The standard library is compiled from `reference/go/src`, unmodified where
possible. `overlay/` contains replacement files with the same relative paths;
the submodule itself is never edited.

## What is replaced

| Package | Treatment |
|---|---|
| `runtime` | Selected files of the oracle, among them the allocator and the collector; the rest in the overlay, implemented by calls into `rt` (04). A function without body named `original_F` in the overlay stands for the original `F` that the overlay replaces |
| `internal/runtime/atomic`, `sync/atomic`, `math/bits` | Compiler intrinsics to LLVM atomics and bit operations. Pointer stores, swaps and CAS go through barrier-aware functions |
| `internal/runtime/maps` | Compiled as is, with the portable group matching and hash |
| `internal/cpu` | Reports no optional instructions, so that the Go variants are used |
| `internal/bytealg` | Searching and comparing in `crates/rt/src/bytealg.rs` and libc, the rest in Go |
| `internal/runtime/syscall/linux`, `syscall` | Raw syscall stubs in `rt` |
| `reflect` | Mostly as is (D4). Patched: `funcLayout` finds the wrapper of 03 for `call`; `MakeFunc`, `makeMethodValue` and `Type.Method` make closures with the stub of their type; `internal/abi` register counts are 0 so arguments use a memory frame. A type made by `FuncOf` that is not in the program has neither, but all its values are closures of `reflect` itself, which `call` runs without them |
| `testing/internal/testdeps` | Overlay without fuzzing, coverage and profiles, which would pull in `crypto`, `os/exec` and `pprof`. Seed corpora are read |
| `internal/buildcfg`, `time/tzdata` | The files `cmd/dist` generates: one in the overlay, the other made by the loader from `lib/time/zoneinfo.zip` |
| `math`, `crypto/*`, `hash/crc32`, `math/big` | Assembly disabled |
| `runtime/cgo` | `Handle`, `Incomplete` and the links to libc functions; its C code is in `rt`, see 05 |

## Assembly

There is no Plan 9 assembler. `purego` and `math_big_pure_go` select Go fallbacks
for `crypto/*` and `math/big`. Other packages select by `GOARCH` only, so the
overlay supplies their generic variants. Performance-critical ones can be given
Rust or LLVM implementations later, one at a time.

## Functions without body

The library reaches the runtime through `//go:linkname` and functions without a
body. `crates/lower/src/link.rs` resolves them against the Go definitions of the
whole program, the intrinsics of `crates/emit` and the `rt_*` functions of
`crates/rt`. A reachable function without implementation is a build error that names
it, so no list has to be maintained.

## Order

The list is orientation only; the actual order is generated from the import graph
(`errors`, for example, needs `internal/reflectlite`). `iter` needs coroutines
(`runtime.newcoro`, `coroswitch`), which are therefore part of M3.

1. `unsafe`, `internal/abi`, `internal/goarch`, `errors`, `internal/cpu`
2. `unicode/utf8`, `math`, `math/bits`, `strconv`, `sync/atomic`, `sync`
3. `internal/reflectlite`, `reflect`, `sort`, `slices`, `maps`, `strings`, `bytes`
4. `syscall`, `time`, `internal/poll`, `io`, `os`, **`fmt`**
5. `context`, `bufio`, `regexp`, `encoding/*`, `testing`, `go/*`
6. `net`, `crypto/*`, `net/http`
7. `cmd/cgo`, `cmd/go`

`fmt` is the milestone that matters: about a quarter of the oracle's `run` tests
import it.
