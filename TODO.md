# TODO

Tasks by milestone (see [design/08-roadmap.md](design/08-roadmap.md)). Take the
first open item, tick it when its tests pass, and update the measurements.
Split items that take more than a day.

## Measurements

| Suite | Result |
|---|---|
| `test/**` `// run` (1076) | 433 pass, 0 fail, 638 unsupported, 5 skipped |
| `test/**` `// errorcheck` without flags (524), one-off measurement | 379 first error on an expected line, 28 on another line, 93 unsupported, 24 wrongly accepted |
| Official sources parsed | 8466 of 8466 |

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
- [ ] Complex numbers
- [ ] Runner: resource limits for tests
- [ ] CI configuration (build, tests, ratchet)

## M2 Full language

- [ ] Typed IR (TIR) and lowering from it
- [ ] Parser error recovery and exact messages; `//line`
- [ ] Runner: `errorcheck`, `compile`, `compiledir`, `rundir`, `runoutput`, `build`
- [ ] Runner: `internal/types/testdata`
- [ ] Port types2: objects, scopes, declarations, cycle detection, aliases
- [ ] Port types2: expressions, conversions, shifts, constants beyond small exponents
- [ ] Port types2: statements, labels, return analysis, several errors per run
- [ ] Port types2: type sets, unification, inference
- [ ] Generic functions and types: instantiation and monomorphisation
- [ ] Generic methods (1.27)
- [ ] Promoted fields as keys in struct literals (1.27)
- [ ] Range-over-func, including defer in the body
- [ ] Language version gates; loop variable semantics before 1.22
- [ ] Order of evaluation between variable reads and calls as in gc
- [ ] Multiple packages, imports, initialisation across packages
- [ ] Package `unsafe`
- [ ] Static initialisation of package variables

## M3 Standard library

- [ ] Type descriptors with the layouts of `internal/abi`
- [ ] Linkname manifest generator and overlay mechanism
- [ ] Intrinsics: atomics, `math/bits`
- [ ] `internal/runtime/maps` replaces the prototype map
- [ ] `runtime` overlay package; `errors`, `sync`, `strconv`, `unicode`
- [ ] PC-line table, `runtime.Callers`, tracebacks
- [ ] `reflect` with call wrappers and make-func stubs
- [ ] Timers, semaphores, simple poller, finalizers, cleanups, weak pointers
- [ ] Coroutines for `iter.Pull`
- [ ] `syscall`, `time`, `os`, `fmt`
- [ ] `testing` with a reduced `testdeps`; run the library's own tests
- [ ] Export data and object cache
- [ ] Minimal cgo: call a C function, reusing `cmd/cgo` and `runtime/cgo/*.c`

## M4 Quality of code

- [ ] Port escape analysis
- [ ] Benchmarks against gc; bounds check elimination
- [ ] DWARF
- [ ] `net`, `crypto/*`, `net/http`

## M5 Scheduler port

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

- [ ] Complete cgo contract, callbacks, threads created by C
- [ ] `c-archive`, `c-shared`
- [ ] Official cgo tests; header and layout comparison
- [ ] Compile `cmd/cgo` and `cmd/go` with dyigo; `compile`/`link` tool protocol

## M8 Completion

- [ ] Decide on user packages containing Go assembly
- [ ] Every test in scope passes or has a written reason
- [ ] Large third-party programs
