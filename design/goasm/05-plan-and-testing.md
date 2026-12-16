# 05 Plan and testing

## Phases

Each phase ends with its tests passing, the checks of the repository (`target/ck2.sh`) unchanged, a commit and a push; TODO.md gets the
phases as a section "A1 Go assembly" with the tasks below.

| Phase | Work | Ends when |
|---|---|---|
| 0. Verify assumptions | a hand-written object with gc's prologue against `rt_tls_g`: a goroutine with more than 64 KiB of stack calling it (growth, not overflow), and one asked to be preempted; a `MOVOA` load from a 16-byte `DATA` table (alignment) | assumptions confirmed or the design adjusted |
| 1. Converter | `crates/goobj`: reader of go1.27.4 objects, ELF writer, names and relocations of 02 | its unit tests: objects of small `.s` files and of the standard library's own assembly (for example `crypto/sha256`), checked against `go tool nm`/`objdump` |
| 2. Build path | loader (`.s` files, constraints), `-gensymabis`, lowering accepts defined bodyless functions, driver runs the assembler and links, cache, the error when the assembler is missing | a package with a `NOSPLIT` leaf function without arguments links and runs |
| 3. Calls into assembly | the ABI0 layout, wrappers, `rt_call_abi0`, the size check | tests/diff programs of 'Tests' 1 pass |
| 4. Runtime entries and stack checks | `runtime·memmove`, `runtime·morestack_noctxt`, `runtime·morestack`, the TLS relocation; DWARF units for names in tracebacks | tests 2 pass, including growth and preemption at a prologue and a fault in assembly |
| 5. Calls from assembly | ABI0 entries for Go functions, package variables used by assembly, `go_asm.h` | tests 3 pass |
| 6. Real packages | the packages of 'Tests' 4, one by one; documentation (README "Missing", design/README) | their tests pass under dyigo; bent's and sweet's failed suites build |
| 7. Later | direct calls without the thunk for small leaf functions; `gcWriteBarrier*` if a package needs it | as needed |

Phases 1 and 2 are the bulk (the object format and the build path); 3 to 5 are small in code but need care.

## Tests

1. **tests/diff programs with their own assembly** (a local package in the test's directory, its expected output from gc): arguments of
   every kind and size (integers of all widths, floats, strings, slices, interfaces, pointers, structs and arrays by value, many
   arguments), several results, functions with and without frames, `NOSPLIT` and with stack checks, data tables (`DATA`/`GLOBL`, local
   and global, aligned loads from them), raw `BYTE` encodings, `CALL` through a register, `DUPOK` symbols, `PCALIGN`, an unknown
   argument size, a receiver, structs and arrays by value, AVX2 code; package variables read and written by assembly; run under the
   four stress modes of `target/rt.sh`.
2. **Runtime interaction**: assembly that calls `runtime·memmove`; a goroutine preempted while it calls assembly with a stack check in a
   loop (the preemption value in `g.stackguard0`); deep recursion through assembly (the overflow is reported, not a crash); a nil pointer
   passed to assembly (a panic with a traceback, as gc gives); collections while assembly holds the only pointer to an object in its
   argument area.
3. **Assembly calling Go**: callbacks with arguments and results, a callback that allocates and triggers a collection, a callback
   that panics (recovered in the caller of the assembly), `go_asm.h` constants and offsets used by the assembly.
4. **Packages from the survey**, with their own tests under `dyigo test`, in this order (from small to hard): klauspost/cpuid/v2,
   twmb/murmur3, mmcloughlin/geohash, zeebo/xxh3, minio/sha256-simd, minio/md5-simd, dchest/siphash, klauspost/reedsolomon,
   minio/simdjson-go, consensys/gnark-crypto, tetratelabs/wazero (its compiler engine enters generated machine code through assembly:
   expected to need more), petermattis/goid (reads gc's `g`: an overlay instead), bytedance/sonic (uses runtime internals and its own
   JIT: may stay out of scope).
5. **Conformance with the standard library's own assembly**: build a standard package with its `.s` files instead of dyigo's
   replacement (for example `crypto/sha256` without the overlay) and run its tests; this exercises the path on code gc's authors
   wrote and tests.
6. **The comparison of analysis/perf**: the suites that did not build (wazero, hugo, minio, ethereum_ethash, ethereum_trie, tile38).

## Risks

- **The object format is internal to gc** and changes between releases; the converter is tied to go1.27.4 like the rest of dyigo, and
  checks the magic and version.
- **Assembly that relies on gc's runtime beyond ABI0** (sonic, wazero): fields of `g` and `m`, `runtime·systemstack`, the scheduler.
  Each such dependency is either provided with dyigo's equivalent or reported as unsupported for that package.
- **Stack alignment and register assumptions** that hold for gc's ABI0 callers but not for the thunk (for example code that reads
  beyond its argument area): found by the tests of real packages.
- **Tracebacks and profiles** show assembly functions less precisely than gc (no pc tables).
- **The assembler binary** becomes a build dependency for such packages, as `cgo` is for packages with `import "C"`.
