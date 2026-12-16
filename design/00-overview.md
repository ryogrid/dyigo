# 00. Overview

## Purpose

Binaries that run **faster than those of the official compiler**, through LLVM and
through optimisations that gc leaves out to keep its compile times short. Longer
compile times are accepted unless they are extreme.

The first large program to compile and to measure is **goopg**, a PostgreSQL clone in
Go (about 280 packages with its dependencies, among them `net/http`, `crypto/tls`, `golang.org/x/sys`
and `golang.org/x/text`). What it needs goes first; parts of the standard library it does not use may
wait. The garbage collector (M6) is expected to matter much for its speed.

## Goals

1. **Language**: accept and reject the same programs as go1.27.4, with the same
   run-time behaviour. `doc/go_spec.html` plus `cmd/compile` define "same".
2. **cgo**: C code compiled against a cgo package links and runs unchanged, with
   the same ABI at the Go/C boundary in both directions.
3. **Code generation through LLVM** only.
4. **Engine**: the goroutine scheduler is a port of that of the official go1.27.4 `src/runtime` in Rust; the allocator and
   the garbage collector are its own files.
5. **Always working**: every milestone ends with a compiler that runs real
   programs, measured by the official tests.

Generated code requires, by default, a processor of the generation of the **Ryzen 7 5700X (Zen 3) or
later** (decided by the user, 2026-12-14): x86-64-v3 (AVX2, BMI1/2, FMA, LZCNT, MOVBE) with AES, PCLMULQDQ,
VAES, VPCLMULQDQ, SHA and ADX, scheduled for Zen 3. AVX-512 is not assumed, since Zen 3 lacks it. `GOAMD64=v1`
to `v4` selects another level, as with gc, whose default is v1. A program started on an
older processor has to say so and exit, as programs built by gc for a higher level do.

The only target is **`linux/amd64`**. Code may rely on it: x86-64 assembly,
its memory model, 64-bit words and Linux system calls need no abstraction layer.

## Non-goals

- Compatibility with Go's *internal* ABI (ABIInternal, Plan 9 assembly, `.a`
  object files, pclntab format). User packages containing Go assembly are
  unsupported until a decision is made in M8.
- `asmcheck` tests and tests matching gc-specific optimisation diagnostics
  (`-m`, `-d=...`). These are recorded as *not applicable*, never as passes.
- Any architecture other than x86-64 and any system other than Linux, the race detector and `-buildmode=plugin`.

## Decision log

| # | Decision | Reason | Rejected alternative |
|---|---|---|---|
| D1 | Emit **textual LLVM IR**, then parse, optimise and emit objects in-process through a small FFI to `libLLVM`'s C API | Needs only the shared library (no dev headers, no `llvm-config`); every module can be dumped and read; exposes all IR features | `inkwell`: typed API, but needs a dev install, and wraps only part of what we need |
| D2 | Runtime is a **Rust static library** (`dyigo-rt`) linked into each program | Requested; keeps the scheduler and GC out of the language being compiled | Compiling Go's own `runtime` package. It depends on compiler intrinsics, Plan 9 assembly and stack maps that LLVM does not give us. Changed in M6 for the allocator and the collector, which hardly do, see 04 |
| D3 | Standard library is the **official Go source**, compiled by dyigo, with a small overlay | The behaviour is then official by construction | Reimplementation |
| D4 | Type descriptors follow **`internal/abi` layouts** exactly | `reflect`, `internal/runtime/maps` and others then compile unmodified | Own format |
| D5 | Goroutine stacks **do not move**. Each is a contiguous, lazily committed reservation; generated code checks for overflow on function entry | LLVM cannot supply the precise maps that copying needs. The same entry check doubles as a preemption poll | Copying stacks; LLVM `split-stack` as intended, with several pieces per stack (its prologue is used, see 04) |
| D6 | Stacks and registers are scanned **conservatively**, the heap **precisely** | Follows from D5. Go itself does this for asynchronously preempted frames (`scanConservative` in `mgcmark.go`) | LLVM statepoints; kept as a fallback, see R1 |
| D7 | Generics by **full monomorphisation** | Simple and fast code; the type checker already rejects infinite instantiation | GC-shape stenciling with dictionaries |
| D8 | Panics unwind through **defer records and a `returns_twice` checkpoint** in functions that defer; `recover` is authorised by an explicit **callee handshake** | Matches Go: deferred calls run on top of the panicking stack. No cost in functions without defer | C++-style landing pads; identifying the caller by return address (broken by tail calls and thunks) |
| D9 | cgo reuses the official **`cmd/cgo`** generator | The generated C is identical, so the C ABI is identical | Own C header parser |
| D11 | Reuse the **C and GNU assembly** files of the official tree unchanged: `src/runtime/cgo/*.{c,h,S}` | Identical behaviour at the C boundary at no cost. There is little else in C: gc and the runtime proper are written in Go and Plan 9 assembly, which must be ported or compiled | Rewriting them in Rust |
| D10 | Type checker is a **port of `types2`**, not a fresh design | Same acceptance, same error text; `errorcheck` tests compare text | New checker |

## Risk register

| # | Risk | Impact | Mitigation |
|---|---|---|---|
| R1 | LLVM keeps only a derived pointer outside its object (strength reduction, one-past-the-end), so a conservative scan misses the object | Use-after-free | Interior pointers are recognised. Loops use the bases of the addresses they compute at the poll (`crates/llvm/src/keep.rs`), so strength reduction cannot drop them. A residual risk remains where code without a loop uses the last elements of an array that fills its size class before and after a call, and the code generator keeps the common address of their end. Stress modes of the collector (04). Last resort: statepoints |
| R2 | Conservative roots retain garbage | Tests of finalizers, `weak` and `AddCleanup` may be flaky | Zero dead stack on reuse; triage such tests individually |
| R3 | Nil dereference is undefined behaviour in LLVM, and `null_pointer_is_valid` does not help: LLVM still deletes unused loads and stores before a faulting load | Lost panics, wrong state after recovery | Checks stay explicit branches in the IR. Only LLVM's machine-level ImplicitNullChecks pass may remove their cost |
| R4 | Data races are undefined behaviour for plain LLVM accesses | Racy programs worse than gc runs them | Busy waits (`for !done {}`) fixed by a compiler barrier on the back edge of loops without post statement (design/o4/07). `unordered` would neither stop LICM nor keep vectorisation. Torn slice headers as with gc |
| R5 | Whole-program builds get slow as the stdlib enters | Slow iteration | One module per package, parallel codegen, then a content-addressed object cache |
| R6 | Size of the engine port (about 30k lines of Go) | Schedule | Closed: the collector is compiled, not ported |
| R7 | libLLVM version drift | Broken builds | Supported version pinned (18 today); all FFI in one crate |
| R9 | Asynchronous preemption is unsafe in LLVM code (write barrier sequences, red zone, TLS addresses) | Lost objects, corruption | Cooperative polls at function entry and loop back-edges; signals only request a poll |
| R10 | LLVM caches thread-local addresses across calls that switch threads | A goroutine uses another M's state | `g` and the stack guard are accessed by single instructions with the segment register; a disassembly test guards it |
| R11 | Address space: reserved stacks limit the number of goroutines | Fewer goroutines or shallower recursion than gc | Reservation size shrinks as the number of goroutines grows (04) |
| R8 | The stdlib reaches into `runtime` through hundreds of linknames | Long tail in M3 | A missing function is a build error that names it (06) |
