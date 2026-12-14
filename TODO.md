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

With other work on the machine, `stack.go` can time out. `chan/goroutines.go` needs 10000 threads.


### Tests of the standard library

Top-level tests with `dyigo test -short`, `DYIGO_GOROOT` being the built oracle. Skipped tests
are not counted; `tests/expected-std.txt` lists those that pass.

| Packages | Number | Pass | Fail |
|---|---|---|---|
| `errors`, `cmp`, `maps`, `slices`, `sort`, `strconv`, `unicode/...`, `iter`, `unique`, `weak` | 12 | 387 | 1 |
| `strings`, `bytes`, `bufio`, `container/...`, `index/suffixarray`, `text/...`, `regexp/...`, `html/...` | 15 | 724 | 0 |
| `math/...` | 6 | 459 | 0 |
| `sync/...`, `context`, `time`, `runtime/debug` | 5 | 382 | 0 |
| `io/...`, `os/...`, `path/...`, `syscall`, `net`, `embed/...` | 12 | 819 | 1 |
| `fmt`, `flag`, `log/...`, `expvar`, `testing/...` | 14 | 338 | 0 |
| `encoding/...`, `hash/...`, `compress/...`, `archive/...`, `image/...`, `mime/...`, `database/sql` | 34 | 999 | 0 |
| `reflect` | 1 | 220 | 0 |
| `go/...` | 16 | 375 | 0 |
| `internal/...` without `coverage` and `fuzz` | 37 | 282 | 0 |
| Total | 152 | 4985 | 2 |

Causes of the failures:

- `unique.TestNestedHandle`: temporaries on the stack keep objects alive, since stacks are scanned
  conservatively.
- `os/signal.TestSignalTrace`: there is no execution tracer.

Not run: `internal/synctest.TestWaitGroupManyBubbles` has 10000 goroutines at a time, each a
thread (M5). The three tests of heap dumps in `runtime/debug` are skipped in the overlay.

### Speed

Milliseconds, the best of 14 runs taken in turn: `tests/bench/mix.go` and `library.go`. "M3" is
the compiler before escape analysis.

| Program | M3 | dyigo | gc |
|---|---|---|---|
| fib | 346 | 346 | 348 |
| matmul | 39.0 | 39.0 | 41.0 |
| tree | 322 | 319 | 148 |
| map | 581 | 336 | 358 |
| sort | 204 | 150 | 154 |
| strings | 222 | 189 | 124 |
| chan | 93.0 | 75.0 | 34.0 |
| marshal | 29.6 | 15.2 | 16.3 |
| unmarshal | 41.6 | 21.3 | 22.7 |
| regexp | 3.6 | 3.0 | 3.0 |
| heap | 15.8 | 15.9 | 16.1 |
| list | 6.1 | 6.1 | 3.2 |
| words | 5.2 | 0.9 | 0.9 |
| sortslice | 2.0 | 2.0 | 2.3 |
| sprintf | 21.3 | 13.5 | 12.7 |
| buffer | 2.3 | 2.0 | 1.6 |
| split | 1.3 | 0.8 | 0.9 |

`tree` and `list` are the allocator, `chan` the scheduler; a part of `strings` is `sync.Pool`.

Official benchmarks with `-cpu 1`, the best of 4 runs taken in turn: the geometric mean of the
time relative to gc, and the sum of allocations per operation.

| Package | Benchmarks | Time / gc | Allocations, dyigo / gc |
|---|---|---|---|
| `sort` | 29 | 0.88 | 56 / 56 |
| `strconv` | 6 | 1.17 | 5 / 5 |
| `encoding/json` | 23 | 0.91 | 155724 / 156084 |
| `regexp` | 58 | 1.04 | 26 / 27 |
| `container/heap` | 1 | 0.85 | 0 / 0 |
| `encoding/binary` | 50 | 0.54 | 29 / 29 |
| `fmt` | 25 | 1.08 | 6426 / 4816 |
| `strings` | 332 | 1.41 | 296 / 296 |
| `bytes` | 269 | 0.93 | 167 / 167 |

In `strings`, `RepeatLarge` is up to 12 times slower: large objects always get fresh pages.

Seconds to build a program, with an empty cache and with all objects in it, 16 threads:

| Imports | M3 | dyigo | dyigo, release build |
|---|---|---|---|
| `fmt` | 2.1 / 0.65 | 2.0 / 0.62 | 2.0 / 0.52 |
| `fmt`, `net/http` | 11.9 / 2.8 | 11.9 / 2.7 | 11.1 / 2.2 |

A program with `fmt`, `sort`, `strings` and `encoding/json` built after one with `fmt` finds 16 of
its 59 modules in the cache (M3: 30 of 80), and compiles 43 instead of 50.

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

Runs in parallel with M5. Part 1 (escape analysis, allocation, speed) is done as far as listed here.

- [x] Port escape analysis (`crates/escape`); inlining and devirtualisation before it (`crates/inline`)
- [x] Map functions by key type, inline comparisons, temporary strings without copies
- [x] Compare benchmarks with gc (tables above)
- [ ] DWARF for debuggers
- [ ] `crypto/*`, `net/http`: run their tests

Open items of part 1, with the places they belong to:

- [ ] Allocation is the largest cost left (`tree`, `list`): `alloc_raw` in `crates/rt/src/gc.rs`. Then
      `sync.Pool` (`rt_proc_pin`) and large objects, which always get fresh pages (`RepeatLarge`)
- [ ] Optimisations that gc leaves out: nothing has been tried yet of a larger inlining budget
      (`MAX_COST` in `crates/inline`), other pass pipelines or processor features (`crates/llvm`),
      link-time optimisation, profiles
- [ ] `fixedbugs/issue46725.go`: LLVM keeps a large result of a `//go:noinline` function in a slot of
      the frame, which the conservative scan sees. It passed while `//go:noinline` was ignored. See
      `clear_dead` in `crates/emit/src/lib.rs`
- [ ] `fmt` allocates a third more than gc in `BenchmarkScanRecursiveInt`; not examined
- [ ] `bytes.Index` and `Count` use SSE2 only, gc AVX2 (`crates/rt/src/bytealg.rs`)
- [ ] Compile time: code generation from TIR is a third of a build with all objects in the cache, and
      sequential (`Emit::program`); only putting modules together is parallel
- [ ] The cache: a package's module contains only the functions that a program reaches, so few modules
      are the same in two programs

Tried without gain: telling LLVM with `llvm.assume` that lengths are not negative (1 % more compile time,
no change in loops with checks of bounds, which LLVM removes by itself).

Known deviations from gc:

- `move2heap` is not ported: an appended slice that escapes in the end is on the heap from the start.
- `s := string(b); m[s]` copies; `m[string(b)]` does not.
- A function with slow statements (appends, map operations, calls) that another one calls from more than
  16 places is not inlined there, unless a result can point to what it allocates (`is_bulky` in
  `crates/inline`). gc has no such limit, but for LLVM each copy is many blocks: `test/rangegen.go`
  took three times as long. In goopg about 600 of 10000 such calls are beyond the 8th copy.
- The inliner's costs are those of gc only approximately: of 926 functions in 17 packages that gc
  inlines, 106 were too expensive here, and 31 others are inlined only here. Closures are not inlined
  into their callers by us, only by LLVM. There are no heuristics by call site (`inlheur`).
- Functions that reach `runtime.GC` by static calls have no objects on the stack.
- `tools/compare-escape.py` over some 40 packages: 7272 allocations, 3 of which are on the stack
  only here and none only with gc; 11675 parameters, 50 of which escape less here and 23 more. Those
  that escape less are of kinds that were examined (contents of maps, comparison of strings in Go
  instead of assembly, monomorphic generic code, the overlay); the 23 were not looked at one by one.

How it was validated beyond the tests: a temporary check in `Heap::drain` that no object on the heap
holds an address of a stack, with a collection at every allocation for 1143 tests of `test/`, and with
`GOGC=1` for the library. It found only wait queues, defer records and padding. It is worth repeating
after changes of `crates/escape`.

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

## G1 goopg compiles and runs

The first large target, see [design/00](design/00-overview.md). Comes before the rest of M4 and M5.

- [x] Modules: `require`, `replace` and `vendor` of `go.mod`, module cache
- [x] Assembly of `golang.org/x/sys/unix`, `x/sys/cpu`; pure-Go variants of `crypto/*`
- [x] `cmd/goopg` builds (1:56 min cold; gc 0:42)
- [ ] `initdb`, start, simple queries; its tests against the binary
- [ ] Benchmark (TPC-H runner, pgbench-like load) against gc, with profiles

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
