# TODO

Tasks by milestone (see [design/08-roadmap.md](design/08-roadmap.md)). Take the
first open item, tick it when its tests pass, and update the measurements.
Split items that take more than a day.

## Measurements

| Suite | Pass | Fail | Unsupported | Not applicable or skipped |
|---|---|---|---|---|
| `test/**` all recipes (2734) | 2417 | 7 | 10 | 300 |
| of these `run` (1053) | 1025 | 7 | 1 | 20 |
| of these `errorcheck` (668) | 549 | 0 | 0 | 119 |
| of these `compile` (532) | 520 | 0 | 0 | 12 |
| `types2` testdata (372) | 371 | 0 | 0 | 1 |

With other work on the machine, `stack.go` can time out.


### Tests of the standard library

Top-level tests with `dyigo test -short`, `DYIGO_GOROOT` being the built oracle. Skipped tests
are not counted; `tests/expected-std.txt` lists those that pass.

| Packages | Number | Pass | Fail |
|---|---|---|---|
| `errors`, `cmp`, `maps`, `slices`, `sort`, `strconv`, `unicode/...`, `iter`, `unique`, `weak` | 12 | 379 | 9 |
| `strings`, `bytes`, `bufio`, `container/...`, `index/suffixarray`, `text/...`, `regexp/...`, `html/...` | 14 | 658 | 13 |
| `math/...` | 6 | 458 | 1 |
| `sync/...`, `context`, `time`, `runtime/debug` | 5 | 377 | 5 |
| `io/...`, `os/...`, `path/...`, `syscall`, `net`, `embed/...` | 13 | 814 | 6 |
| `fmt`, `flag`, `log/...`, `expvar`, `testing/...` | 14 | 329 | 9 |
| `encoding/...`, `hash/...`, `compress/...`, `archive/...`, `image/...`, `mime/...`, `database/sql` | 30 | 651 | 4 |
| `go/...` | 16 | 375 | 0 |
| `internal/...` without `coverage` and `fuzz` | 37 | 258 | 1 |
| `runtime`, the test files listed in `overlay/MANIFEST` | 1 | 152 | 20 |
| Total | 148 | 4451 | 68 |

`text/template`, `encoding/{json,gob,xml,binary}`, `reflect` and `internal/reflectlite` are not in
the table. Causes of the failures:

- 45 count allocations, which needs escape analysis (M4).
- `unique.TestHandle` and `TestNestedHandle`: temporaries on the stack keep objects alive, since
  stacks are scanned conservatively.
- `os/signal.TestSignalTrace`: there is no execution tracer.
- `runtime`: 11 need profiles or the tracer, 4 the rest of the cgo contract (M7), one escape analysis, and
  `TestCgoCallbackX15`, `TestFakeTime`, `TestRuntimePanic` and `TestBadTraceback` are about gc's own means.

The three tests of heap dumps in `runtime/debug` are skipped in the overlay.

## M0 Foundation

- [x] Initialise the repository, remote and submodule
- [x] Licence, notice
- [x] Design documents
- [x] Independent agent review, findings resolved (`design/09-review.md`)

## M1 Walking skeleton

- [x] LLVM through textual IR and a minimal FFI
- [x] Scanner and parser for the complete 1.27 syntax, first error only
- [x] Constants, interned types, checker for the M1 subset
- [x] Lowering: control flow, all operators, strings, slices, maps, structs, arrays
- [x] Functions, closures, methods, embedding, interfaces, type switches
- [x] defer, panic and recover with the callee handshake
- [x] Goroutines as threads, channels, select, deadlock detection
- [x] Stop-the-world mark and sweep collector, GC stress mode
- [x] `dyigo check/build/run/emit-llvm`
- [x] Runner for the official `// run` tests, ratchet list
- [x] Differential tests against the official go1.27.4
- [x] Complex numbers
- [ ] Runner: resource limits for tests
- [x] CI configuration (build, tests, ratchet)

## M2 Full language

- [x] Typed IR (TIR) and lowering to and from it
- [x] Parser error recovery and exact messages; `//line`; label and branch checks
- [x] Runner: all recipes of the official test driver
- [x] Runner: `internal/types/testdata`
- [x] Port of types2: objects, scopes, declarations, cycles, aliases
- [x] Port of types2: expressions, conversions, shifts; port of go/constant
- [x] Port of types2: statements, labels, return analysis, several errors per run
- [x] Port of types2: type sets, unification, inference
- [x] Generic functions, types and methods (1.27) by monomorphisation
- [x] Promoted fields as keys in struct literals (1.27)
- [x] Range-over-func, including defer, goto and return in the body
- [x] Language version gates; loop variable semantics before 1.22
- [x] Order of evaluation between variable reads and calls as in gc
- [x] Package loader, multiple packages, initialisation across packages
- [x] Package `unsafe`
- [x] Static initialisation of package variables

- [x] Checks gc makes outside types2: directives, `go:embed`, linknames, incomplete
      types, import paths
- [x] Size limits: types, stack frames and constants too large for the target

Left over, without a failing test:

- [ ] Size limits in instances of generic functions
- [x] `go:embed`

## M3 Standard library

- [x] Overlay for the standard library; functions without implementation are build
      errors (instead of the planned manifest of linknames)
- [x] Generated files `internal/buildcfg/zbootstrap.go` and
      `internal/runtime/sys/zversion.go`, in the overlay
- [x] Type descriptors with the layouts of `internal/abi`
- [x] Split the module so that packages are compiled in parallel
- [x] Intrinsics: atomics, `math/bits`
- [x] `internal/runtime/maps` replaces the prototype map
- [x] `runtime` overlay package; `errors`, `sync`, `strconv`, `unicode`
- [x] PC-line table, `runtime.Callers`, tracebacks
- [x] `reflect` with call wrappers and make-func stubs
- [x] Timers, semaphores, network poller, bubbles of `testing/synctest`, finalizers, cleanups, weak pointers
- [x] Coroutines for `iter.Pull`
- [x] `syscall`, `time`, `os`, `fmt`
- [x] `testing` with a reduced `testdeps`; run the library's own tests
- [x] Object cache, by the content of each module
- [x] Minimal cgo, reusing `cmd/cgo`: calls in both directions, threads created by C, pointer
      checks (see [design/05](design/05-cgo-abi.md) for what M7 adds)

## M4 Quality of code

Runs in parallel with M5.

- [ ] Port escape analysis
- [ ] Benchmarks against gc; bounds check elimination
- [ ] DWARF
- [ ] `net`, `crypto/*`, `net/http`

## M5 Scheduler port

Many goroutines on few threads, switched in user space (see [design/04](design/04-runtime.md)).

- [x] Stop-the-world and root enumeration interface
- [x] `getg` without addresses in TLS, context switch, system stack, disassembly test
- [x] Reserved stacks with entry checks
- [x] G, M, P, run queues, work stealing, sysmon, syscalls
- [x] Cooperative preemption
- [x] Channels, select, semaphores, timers with per-object locks: the official files
- [x] netpoll with epoll
- [x] Prototype collector on the new scheduler
- [x] Runtime scheduler and channel tests

M5 was closed in a working state; what is left is below. How things work and what was tried is in
design/04, "State at the end of M5".

Checks of commit 7767ef7: all ratchets, `cargo test --workspace`, and the tests of cgo as before.
Measured with `tests/bench/mix.go` on a shared machine with 16 processors whose load varied, dyigo / gc:
chan 40 to 72 / 36 to 65 ms, spawn 77 to 146 / 13 to 20 ms, fib 361 to 542 / 378 to 612 ms, matmul 41 to 57 /
44 to 77 ms. A million parked goroutines: 4.3 GiB
resident and 3.9 GiB of page tables (gc: 2.6 GiB), 9.7 s to start them (gc: 1.7 s).

- [ ] Memory of parked goroutines: 8.2 GiB with the page tables, the target was 8 (`rt/src/stack.rs`)
- [ ] First use of a stack: 20000 goroutines that block take 60 to 110 ms the first time, 15 to 40 ms later
      (gc: 9 to 14 ms) (`stack.rs`, `free_stacks` in `proc.rs`)
- [ ] Data races on plain LLVM accesses, R4 (`Emit::load` and `Emit::store` in `crates/emit/src/lib.rs`)
- [ ] CPU, memory, block and mutex profiles; execution tracer; `faketime` (`overlay/runtime/mprof.go`,
      `trace.go`). The setters of the block and mutex profiles are accepted without effect
- [ ] Closures and captured variables in the official files are allocated, for example one per
      unbuffered send: should go away with escape analysis
- [ ] A conservative scan can keep garbage: see the list of causes in design/04
- [ ] Marking uses one thread (M6)

## M6 GC port

- [ ] Size classes, mheap, mcentral, mcache, heap bitmaps
- [ ] Write barriers on every path
- [ ] Concurrent mark, assists, pacer
- [ ] Background sweep, scavenger, `GOMEMLIMIT`
- [ ] Green Tea
- [ ] Runtime GC tests

## M7 cgo and tools

- [ ] Export data, so that packages can be checked and lowered separately (needed by
      the `compile` tool protocol)
- [ ] Complete cgo contract (the failing tests of `crash_cgo_test.go`): `SetCgoTraceback`, `runtime/cgo/*.c`, forwarding of signals
- [ ] cgo in the standard library (`net`, `os/user`), SWIG
- [ ] Cache for the output of cgo and C compilers; inspection of linker inputs as in `cmd/go`
- [ ] `c-archive`, `c-shared`
- [ ] Official cgo tests; header and layout comparison
- [ ] Compile `cmd/cgo` and `cmd/go` with dyigo; `compile`/`link` tool protocol

## M8 Completion

- [ ] Decide on user packages containing Go assembly
- [ ] Every test in scope passes or has a written reason
- [ ] Large third-party programs
