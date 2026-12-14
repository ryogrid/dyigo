# TODO

Tasks by milestone (see [design/08-roadmap.md](design/08-roadmap.md)). Take the
first open item, tick it when its tests pass, and update the measurements.
Split items that take more than a day.

## Measurements

| Suite | Pass | Fail | Unsupported | Not applicable or skipped |
|---|---|---|---|---|
| `test/**` all recipes (2734) | 2408 | 16 | 10 | 300 |
| of these `run` (1053) | 1016 | 16 | 1 | 20 |
| of these `errorcheck` (668) | 549 | 0 | 0 | 119 |
| of these `compile` (532) | 520 | 0 | 0 | 12 |
| `types2` testdata (372) | 371 | 0 | 0 | 1 |

With other work on the machine, `stack.go` and `fixedbugs/issue27695.go` can time out.
All passing `run` tests also pass with a collection at every allocation, except
16 that take too long. `net/http` and everything it imports type checks without errors.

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
- [ ] `go:embed`: `dyigo build` reports it as unsupported

## M3 Standard library

- [ ] Linkname manifest generator; use of the loader's overlay
- [x] Generated files `internal/buildcfg/zbootstrap.go` and
      `internal/runtime/sys/zversion.go`, in the overlay
- [x] Type descriptors with the layouts of `internal/abi`
- [ ] Linkname manifest generator; use of the loader's overlay; generated files
      `internal/buildcfg/zbootstrap.go` and `runtime/internal/sys/zversion.go`
- [x] Split the module so that packages are compiled in parallel
- [x] Intrinsics: atomics, `math/bits`
- [x] `internal/runtime/maps` replaces the prototype map
- [x] `runtime` overlay package; `errors`, `sync`, `strconv`, `unicode`
- [x] PC-line table, `runtime.Callers`, tracebacks
- [x] `reflect` with call wrappers and make-func stubs
- [x] Timers, semaphores, simple poller, finalizers, cleanups, weak pointers
- [x] Coroutines for `iter.Pull`
- [x] `syscall`, `time`, `os`, `fmt`
- [ ] `testing` with a reduced `testdeps`; run the library's own tests
- [ ] Export data and object cache
- [x] Minimal cgo, reusing `cmd/cgo`: calls in both directions, threads created by C, pointer
      checks (see [design/05](design/05-cgo-abi.md) for what M7 adds)

## M4 Quality of code

- [ ] Port escape analysis
- [ ] Benchmarks against gc; bounds check elimination
- [ ] DWARF
- [ ] `net`, `crypto/*`, `net/http`

## M5 Scheduler port

Replaces the one kernel thread per goroutine of the prototype by M:N scheduling:
many goroutines on few threads, switched in user space. Runs in parallel with M4.

- [ ] Stop-the-world and root enumeration interface
- [ ] Opaque `getg`, context switch, system stack thunks, disassembly test
- [ ] Reserved stacks with entry checks
- [ ] G, M, P, run queues, work stealing, sysmon, syscalls
- [ ] Cooperative preemption
- [ ] Channels, select, semaphores, timers with per-object locks
- [ ] netpoll with epoll
- [ ] Prototype collector on the new scheduler
- [ ] Runtime scheduler and channel tests

## M6 GC port

- [ ] Size classes, mheap, mcentral, mcache, heap bitmaps
- [ ] Write barriers on every path
- [ ] Concurrent mark, assists, pacer
- [ ] Background sweep, scavenger, `GOMEMLIMIT`
- [ ] Green Tea
- [ ] Runtime GC tests

## M7 cgo and tools

- [ ] Complete cgo contract: `SetCgoTraceback`, `runtime/cgo/*.c`, forwarding of signals
- [ ] cgo in the standard library (`net`, `os/user`), SWIG
- [ ] Cache for the output of cgo and C compilers; inspection of linker inputs as in `cmd/go`
- [ ] `c-archive`, `c-shared`
- [ ] Official cgo tests; header and layout comparison
- [ ] Compile `cmd/cgo` and `cmd/go` with dyigo; `compile`/`link` tool protocol

## M8 Completion

- [ ] Decide on user packages containing Go assembly
- [ ] Every test in scope passes or has a written reason
- [ ] Large third-party programs
