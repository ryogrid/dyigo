# Go assembly in packages outside the standard library

Status: built (phases 0 to 5; phase 6 in progress, see TODO.md A1). Design reviewed (see "Review" at the end).

dyigo compiles Go source only. Packages whose `.s` files implement Go functions (`func f(x int) int` without a body in Go, `TEXT
·f(SB)` in assembly) cannot be built unless a build tag selects a portable alternative (dyigo sets `purego` and `noasm`). The standard
library's assembly is replaced by overlays and the Rust runtime; third-party assembly is not. In the comparison with gc on
golang/benchmarks (analysis/perf/README.md) this alone kept 6 of bent's 47 suites and sweet's tile38 from building, and a scan of
a module cache of 858 modules finds about 20 that need assembly on amd64 without an alternative, many of them common dependencies
(CPU feature detection, SIMD hashing, compression, JSON, cryptography).

This directory designs support for them.

| Document | Contents |
|---|---|
| [01-survey.md](01-survey.md) | What assembly in the wild uses, measured on 27 modules |
| [02-assembling.md](02-assembling.md) | How `.s` files become object files: gc's own assembler, and conversion of its objects to ELF |
| [03-calling-conventions.md](03-calling-conventions.md) | Calls between dyigo's code and assembly (ABI0), the runtime functions assembly calls, `g`, stack checks, the collector |
| [04-build-integration.md](04-build-integration.md) | Loader, symbol ABIs, `go_asm.h`, driver, cache, errors |
| [05-plan-and-testing.md](05-plan-and-testing.md) | Phases, tasks, tests, risks |

## Decisions in short

1. **Assemble with gc's assembler** (`go tool asm` of go1.27.4, which dyigo already uses through `tools/build-oracle.sh` for `cgo`),
   not with a translator of Plan 9 syntax: it encodes every instruction the Go toolchain knows (AVX-512, `BYTE` sequences, macros,
   `#include`, `go_asm.h`), exactly as gc would. A small converter turns its Go object files into ELF relocatable objects, mapping
   relocations and symbol names to dyigo's.
2. **ABI0 only.** No package outside the standard library defines `<ABIInternal>` functions (survey). Calls from dyigo's code go
   through generated wrappers that lay out arguments and results on the stack as Go's stack ABI does, via one thunk in the runtime;
   calls from assembly to Go functions go through generated ABI0 entry points.
3. **Keep the assembler's stack checks.** dyigo's goroutine structure has gc's layout for its first three words (`stack.lo`,
   `stack.hi`, `stackguard0`), its `g` is in TLS (`rt_tls_g`), and `stackguard0` holds the moving limit of a growing stack or gc's
   preemption value. So the prologue that gc's assembler inserts (`MOVQ FS:0, R14` with a TLS relocation; `CMPQ SP, 16(R14)`, or
   `LEAQ -n(SP), R12; CMPQ R12, 16(R14)`) works once the relocation points at `rt_tls_g`; `runtime·morestack_noctxt` and
   `runtime·morestack` become dyigo functions that preempt or grow the stack. Code that reads other fields of `g` is not supported.
4. **Nothing changes for code without assembly.** The support is used only for packages with `.s` files that implement functions.

## Review

An agent reviewed the first version against the go1.27.4 sources and the dyigo tree, and assembled test files with the oracle's
assembler. Corrected in all documents: dyigo's goroutine structure matches gc's only in its first 24 bytes (petermattis/goid reads
`goid` at gc's offset and is therefore not supported as is); dyigo's stacks grow, so `morestack` grows them instead of reporting an
overflow; the prologue uses `R14` and `R12`, and functions that need a context call `runtime·morestack`; `R_TLS_LE` has no symbol;
`CALL reg` gives an `R_CALLIND` marker to ignore; symbol names are escaped (`objabi.PathToPrefix`), local `<>` symbols have the ABI
`static` and no `<>`, references are in several index spaces; `go_asm.h` has no floats; `_test.s` files belong to the package; in cgo
packages all `.s` files go to the C compiler. Added: package variables used by assembly, alignment of data and text, `DUPOK`, an unknown
argument size, functions referenced only from assembly, the order of the build steps, the ABI0 layout of receivers and aggregates, the
size of argument areas, auxiliary references, DWARF for names in tracebacks.
