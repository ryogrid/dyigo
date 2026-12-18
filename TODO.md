# TODO

Tasks by milestone (see [design/08-roadmap.md](design/08-roadmap.md)). Take the
first open item, tick it when its tests pass, and update the measurements.
Split items that take more than a day.

## Order of work

As asked on 2026-12-16; earlier open items keep their place after these.

1. **S1 Goroutine stacks** (below, analysis/reduce-goroutine-stack): O3 dense slots with overflow segments, then O1 shrinking in
   place at collections. In progress.
2. [x] **M7 cgo in the standard library** (`net`, `os/user`): the files that import "C", as gc builds them with cgo.
3. [x] **M7 the rest of the cgo contract**: `runtime.SetCgoTraceback`, forwarding of signals to handlers of C. Open:
   `runtime/cgo/*.c` and library modes (M7 below); tests that need CPU profiles.
4. **O5** (below): ten techniques of the catalogue, in order (asked on 2026-12-17).
5. Then the open items as before: B1-7 (P-256, peak memory; bent again for the suites that build now, and the report), O4 item 7
   (R4, branch `wip/r4-busywait`), O4's items of compatibility.


## L: hints and options for LLVM (survey/llvm-hint-and-options), in the survey's order, without profiles

1. [x] **Allocator attributes** (A1 and A4 for new objects): `allockind("alloc,zeroed")`, `dereferenceable`, `align` on the
   calls in `allocate` (design/llvm-hints/01, reviewed): goopg neutral, text −6.6 KB.
2. [-] **Tail duplication threshold** (B1): measured (design/llvm-hints/02): text +1.1 %, no gain; not adopted.
3. [x] **`noundef`** (A2) on parameters, results and loads with `!range`, except packed words (design/llvm-hints/03, reviewed):
   goopg neutral, text −5.6 KB. `DYIGO_NO_NOUNDEF` turns it off.
4. [-] **Function specialization of literal constants** (B2): measured (design/llvm-hints/04-05-options.md): text +10 %, TPC-H
   within noise; not adopted. O5.11 stays.
5. [x] **DFA jump threading and LoopVersioningLICM** (B3): DFA no change, not adopted; LoopVersioningLICM on by default (TPC-H 2–4 %
   faster, text +13 KB).
6. [x] **`dereferenceable_or_null`/`align` on pointers to structs with pointers, `!nonnull` on itab and func value words** (A4, A6)
   (design/llvm-hints/06, reviewed): text −43 KB, speed within noise.
7. [x] **Fields and globals read in loops, out of them** (from bench/fft): versioned loops with a run-time check that the written
   slices do not overlap what is read (design/llvm-hints/07, reviewed). Methods looping over slice fields are vectorized (micro-
   benchmark 2x); goopg and the FFT neutral.

## Measurements

| Suite | Pass | Fail | Unsupported | Not applicable or skipped |
|---|---|---|---|---|
| `test/**` all recipes (2734) | 2423 | 1 | 10 | 300 |
| of these `run` (1053) | 1031 | 1 | 1 | 20 |
| of these `errorcheck` (668) | 549 | 0 | 0 | 119 |
| of these `compile` (532) | 520 | 0 | 0 | 12 |
| `types2` testdata (372) | 371 | 0 | 0 | 1 |

With other work on the machine, `stack.go` can time out. Counts of commit f59c9f8; goopg against gc at that commit: TPC-H elapsed
0.78 (`GOGC=off`) and 0.80 (`GOGC=100`), `pgbench -S` CPU per transaction 287 against 312 us (see README.md).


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
| `internal/...` without `coverage` and `fuzz` | 37 | 283 | 0 |
| `runtime`, the test files listed in `overlay/MANIFEST` | 1 | 153 | 19 |
| Total | 153 | 5139 | 21 |

Causes of the failures:

- `unique.TestNestedHandle`: temporaries on the stack keep objects alive, since stacks are scanned
  conservatively.
- `os/signal.TestSignalTrace`: there is no execution tracer.
- `runtime`: 11 need profiles or the tracer, 4 the rest of the cgo contract (M7), and
  `TestCgoCallbackX15`, `TestFakeTime`, `TestRuntimePanic` and `TestBadTraceback` are about gc's own means.

The three tests of heap dumps in `runtime/debug` are skipped in the overlay.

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

- [x] Optimisations that gc leaves out: see "O1 Optimisation"
- [ ] `fixedbugs/issue46725.go`: LLVM keeps a large result of a `//go:noinline` function in a slot of
      the frame, which the conservative scan sees. It passed while `//go:noinline` was ignored. See
      `clear_dead` in `crates/emit/src/lib.rs`
- [x] `fmt` allocates a third more than gc in `BenchmarkScanRecursiveInt`: now the same (O4 item 6)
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
after changes of `crates/escape`. It was repeated after the merge with the scheduler, whose channels keep
addresses of elements on stacks in sudogs: 1169 run tests with a collection at every allocation, and goopg with
`GOGC=10`. It found sudogs, defer records, strings of the arguments of the program and padding only.

## O1 Optimisation

Aim: faster code than gc's. The measure is TPC-H on goopg, but nothing is made for goopg. How it works is in
[design/03](design/03-codegen.md), "Processor" to "Profiles", and [design/04](design/04-runtime.md), "Stack checks and polls".
It was merged at the user's request before all measurements were done.

**What is in, and what it gained.** User cycles and instructions relative to gc (default `GOAMD64`), geometric mean over the 22 queries
on 1/20 of the data of SF=1, no parallel workers, `GOGC=100`, paired runs, spread 0.5 to 1 %. gc against a copy of itself
gives 0.998. **The figures of this table are from before the merge with M6**; those after it follow below.

| State, each with all above | Cycles | Instructions |
|---|---|---|
| M5 | 1.040 | 1.104 |
| Processor level `zen3`, intrinsics, `swiftcc`, no stack checks in leaves, implicit checks for nil, imports across modules, large structs by address | 0.909 | 0.975 |
| Devirtualisation, caches for itabs, `rt_bcmp`, cheaper polls, facts for LLVM | 0.861 | 0.933 |
| Lifetimes of temporaries, `O3` instead of `O2` (that alone: 0.873 to 0.850) | 0.850 | 0.911 |
| Escape of arguments of interface calls, zeros by words, tail calls in wrappers, literals as data | 0.835 | 0.912 |
| Combined loads of bytes, small fields packed into registers | 0.825 | 0.904 |
| Budget of 200 for inlining on TIR | 0.810 | 0.863 |
| Threshold of 600 for inlining in LLVM | 0.785 | 0.850 |
| With a CPU profile from a run of gc's program (measured with the state of 0.835) | 0.628 | 0.727 |
| For comparison: gc with `GOAMD64=v3` | 0.985 | 0.998 |
| gc with the same profile | 0.890 | 0.912 |

Against gc with `GOAMD64=v3`, a state of 0.802 was 0.812. Local linkage and moving of functions to the only module that uses them
were measured with `tests/bench/library.go` only: instructions 7417 to 7204 million, 7164 with the final limits (gc:
9333 to 10098).

Small programs: a call through an interface with one implementation 1.58 to 0.47 ns (gc 2.50), with three types in turn 11.3
to 2.3 (gc 12.5), `sort.Sort` 1.33 to 0.87 (gc 1.43) (`tests/bench/dispatch.go`); CRC-32 of 32 KB: IEEE 22 GB/s (gc 13),
Castagnoli 27 (gc 22).

In goopg, 5290 calls of interface methods have the following numbers of possible targets: none 36, one 655, two 243,
three 201, four 1426, more the rest. The hot ones are calls of `executor.Operator.Next` with 78 targets, so only the profile
helps there. Of 6161 calls of func values, 2746 have one possible target, 601 two.

**With M6** (SF=1, 22 queries, default workers, no profile, quiet machine, commit 6ed07b2, before the changes for huge functions below):

| | gc | its copy | gc, `GOAMD64=v3` | dyigo |
|---|---|---|---|---|
| TPC-H, `GOGC=100`, 4 rounds, elapsed, geometric mean | 1.00 | 1.00 | 1.01 | **0.87** |
| CPU time of the server per round | 258 s | 259 s | 268 s | 191 s |
| TPC-H, `GOGC=off`, 3 rounds, elapsed, geometric mean | 1.00 | 1.01 | | **0.85** |
| `pgbench -S`, 100 clients, CPU time per transaction | 306.6 us | 306.7 | 310.7 | 313.1 |
| Instructions, 8 queries, no parallel workers | 1.00 | 1.00 | | 0.70 |

**Huge functions.** Functions with more than 2 MiB of IR were not optimised at all, among them `Parse` of goopg's SQL parser (yacc) and
`evalFuncCall`. Now only those without loops are left out, which are tables. With that alone `Parse` became
slower: LLVM split its variables of 1584 bytes into some 200 values, which moved between stack slots in each round of the loop. Variables
of more than 256 bytes are kept whole now (`keep_whole`). Parsing the query of `pgbench -S`: 22.1 us split, 5.8 us
whole, gc 5.9. Building goopg takes 101 s instead of 173 s.

**State of 353439e** (quiet machine, gc = 1.00, "before" is 6ed07b2 measured in the same run):

| | gc | before | 353439e |
|---|---|---|---|
| TPC-H, `GOGC=off`, 22 queries, 3 rounds, elapsed, geometric mean | 1.00 | 0.86 | **0.84** |
| Sum of the queries | 19.30 s | 16.88 s | 16.32 s |
| CPU time of the server per round | 264 s | 197 s | 192 s |
| `pgbench -S`, 100 clients, 4 rounds, CPU time per transaction | 299.8 us | 314.5 us | **282.5 us** |
| Transactions per second | 47,200 | 45,500 | 50,100 |
| Instructions, 8 queries, no parallel workers | 1.00 | 0.71 | 0.71 |

**Maps and random numbers** (the commit that adds this text). Hash and comparison of keys that are structs or arrays have functions made for
the type (`equal_func`, `hash_func` in `crates/emit/src/calls.rs`) instead of a walk over the descriptor: a lookup with
a key of three numbers and a string takes 18.4 ns instead of 68.9 (gc 17.6), with 12 bytes 17.4 instead of 20.1 (gc 12.1).
`chacha8rand` uses SSE2 (`crates/rt/src/chacha8.rs`): `rand.Uint64` 3.41 ns, gc 4.39. On goopg there is no difference beyond the noise:
`pgbench -S` 278.0 us against 278.9 before (gc 297.5), TPC-H 0.86 against 0.85, the same instructions.

What remains above gc in the profile of `pgbench -S`: waiting for locks of the runtime (`lock_slow`, 0.9 % of the CPU time, below semacquire1;
gc has the newer `lock_spinbit.go`, 0.1 %), and `sweep` (0.6 against 0.2 %).

With a profile, goopg now takes 691 s (1639 s of processor time, 8.1 GB) to build and has 137 MB: that has to be bounded before
profiles are of use. It was not measured further.

**Escape analysis beyond gc** (design/03, "Inlining and escape analysis"): stores through pointers, and memory of the caller for results.
Objects per transaction of `pgbench -S`: gc 618, before 561, now 487; bytes 61.0, 57.7 and 54.6 KB. User instructions per transaction 1.5 % fewer,
cycles about 1 % (gc 875 thousand instructions, before 721, now 709). What gives an object its place on the heap in goopg, by gc's
explanation: returned 32 %, stored through a pointer 20 %, in the library 16 %, growth of slices and maps 10 %. Following the stores alone saved
0.4 %: most end in objects that live longer anyway.

**Checks of indices in loops** (design/03, "Loops without checks of indices"). How much there is at most, in instructions of goopg:
without any checks of indices and slices, and without polls in loops, TPC-H needs 4.5 % fewer (polls 1.5), `pgbench -S` 5 %. goopg works on one row at a
time, with few long simple loops. The second version of small loops leaves TPC-H as it was (same instructions, cycles 0.69 against 0.70 of gc) and
`pgbench -S` too (same instructions, cycles about 1 % more, with other work on the machine). Sums over slices are 7 times as fast.
Not done: loops whose bounds are fields of pointers, and polls once per many rounds instead of each round.

**Not measured:**

- Profiles together with M6: left out at the user's request
- `GOAMD64=v1` to `v4` against `zen3` on goopg
- The tables under "Speed" above, which are from M4

**Cost.** Building goopg without the cache takes gc 42 s, the merged state 173 s (756 s of processor time, 3.9 GB, machine in use). Here it was 116 s with M5, 91 s (502 s of processor time, 5.1 GB) before the
larger limits for inlining, and 776 s of processor time and 5.8 GB with them. The program grew from 69 to 83 MB.

**Off by default:** profiles, unless `-pgo=file` is given or the main package has a `default.pgo`. Experiments:
`DYIGO_PASSES` replaces the passes of LLVM, `DYIGO_LLVM_ARGS` adds options, `DYIGO_DEVIRT=1` prints statistics.

**Package runtime** gets less, since it relies on more than the language promises: its functions are neither imported nor moved to other
modules, those with loops are not inlined elsewhere, and interface calls in it stay.

**Known failures:** `fixedbugs/issue32477.go` (conservative stacks). `rangegen.go` compiles in 35 s (17 s before O1), so the limit of
`dyigo-testdir` is 180 s now, for CI.

**Checks** on the commit that adds this text, unless another one is given:

| Check | Result |
|---|---|
| `test/` | 1 fails (above), ratchet holds |
| `cargo test --workspace` | passes |
| Standard library, all packages of `tests/expected-std.txt`, with cgo and `runtime` | ratchet holds; `TestDisableSSE3` of internal/cpu skips itself |
| Data of types2 | no unexpected failures |
| `tests/gc/run.sh`, 20 modes | all ok |
| `tools/check-barriers.py`, with and without optimisation | no barriers where none may be |
| `tests/diff/bigresults.go` under stress | 24,804 runs, no crash (396598d) |
| All `run` tests with `DYIGO_GCSTRESS=1 GODEBUG=clobberfree=1,gccheckmark=1`, with the escape analysis beyond gc | 1031 pass, only `issue32477.go` fails |
| goopg, TPC-H, 22 queries | same results as gc (396598d) |
| Stress of the scheduler | **not run since the merge with M6** |

These checks found errors that O1 had brought, now fixed: loops that call only functions without a check of the stack, through func values,
in `sync/atomic` or in crates/rt, had no poll, so the world could not stop (`tests/diff/preempt.go`); calls in functions inlined into
the wrapper of a `go` statement were never inlined; finalizers with results in registers got wrong arguments
(`tests/diff/finalizers.go`); a stale pointer in rax kept objects alive in `runtime.GC` (package weak). Found under stress, from M6:
a nil dereference while the collector was about to stop the goroutine ended the program instead of panicking (`fault` in `crates/rt/src/signal.rs`;
`nilptr2.go`, 1 in 400 runs, now none in 2080).

**Tried without gain:** a higher budget only for calls in loops (0.831 against 0.810 for 200 everywhere); a budget of 500 for
inlining (969 s of processor time, 8 GB; not measured); `allockind` for the allocator, which crashes InstCombine of LLVM 18; type-based aliasing and
invariant data of strings, which would be wrong (design/03).

**Open**, and how to resume:

- [ ] Method values (`f := x.M; defer f()`) and method expressions do not forward the recover handshake, so `recover` in `M` returns nil
      there, unlike gc (found in the review of design/o2/05-recover-reachability.md)

- [ ] Do the measurements listed above. `tools/tpch/README.md` describes the method. Its scripts were cleaned up from
      those that were used, but have not been run in this form
- [ ] The inlining limits cost much compile time: find the calls that matter (`MAX_COST` in `crates/inline/src/lib.rs`, `-inline-threshold` in
      `crates/llvm/src/lib.rs`, `IMPORT` in `crates/emit/src/units.rs`)
- [ ] Devirtualisation: the types that reach a call are all those with the method that are converted anywhere; a flow
      analysis by fields and variables would find fewer (`crates/inline/src/devirt.rs`)
- [ ] Profiles: counts of functions and a summary for LLVM, so that it optimises cold code for size
- [x] Allocation functions are Go code now: LLVM does not know that their results alias nothing (done in O2 item 2) (`allocate` in `crates/emit/src/barrier.rs`)
- [ ] `crypto/sha256` and others with the instructions of the processor; hashes of strings with AES
- [x] Versions of loops without checks of bounds (commit 5a4a3a6, `crates/inline/src/bounds.rs`)
- [x] R4: plain loads and stores that race (O4 item 7)

## O2 Optimisations at the level of Go

Ten techniques of sections 1 to 11 of [design/go-appricable-optimization-methods.md](design/go-appricable-optimization-methods.md)
that dyigo does not have, that LLVM cannot do since they depend on what Go means, and whose cost fits their expected use. In this order;
each gets a design in [design/o2/](design/o2/) that an agent reviews before it is built.

1. [x] **Defers without checkpoints** (4, open-coded defers, panic and recover reachability). A function with `defer` now takes a checkpoint
   (`rt_checkpoint`, `returns_twice`), which keeps LLVM from optimising it well; goopg unlocks most mutexes in defers.
   Done (design/o2/01-defers.md): `pgbench -S` 2 % fewer instructions (694 to 679 thousand per transaction), TPC-H the same; the cycles
   were measured with other work on the machine and are to be measured again.
2. [x] **What calls of the runtime do to memory** (11, attribute inference; 6, redundant pure calls). Map lookups, itab lookups and the like
   read memory only, so that LLVM may merge two lookups and move them out of loops.
   Done (design/o2/02-runtime-calls.md): no measurable change in goopg (`pgbench -S` 675 against 675 thousand instructions, TPC-H the same).
3. [x] **Read-only globals** (11). Package variables with static data that nothing writes after initialisation become constants.
   Done (design/o2/03-read-only-globals.md): 1156 of 11188 globals of goopg, used in 5218 places; no measurable change of its instructions.
4. [x] **Type switches by binary search** (3, type switch simplification). The cases are compared one by one now; gc searches the hashes.
   Done (design/o2/04-type-switches.md): a jump table on bits of the hash. goopg: the same instructions; cycles to be measured on a quiet machine.
5. [x] **Deferred interface methods and func values that cannot recover** (4, panic/recover reachability), in place of "calls of interface
   methods with few targets", which is already there (`crates/inline/src/devirt.rs`, up to three targets) and which the choice missed.
   `defer rows.Close()` through an interface keeps the checkpoint of item 1, although no method of that name in the program recovers.
   Done (design/o2/05-recover-reachability.md): `pgbench -S` about 3 % fewer cycles (1000 against 1030 thousand per transaction, with other
   work on the machine), the same instructions.
6. [x] **Switches over constant strings** (8, switch simplification): by length, then by binary search, instead of one comparison per case.
   Done (design/o2/06-string-switches.md): by length, then by words of up to 8 bytes, which LLVM makes switches of. 358 such switches in goopg.
7. [x] **No zeroing of memory that is overwritten at once** (7, redundant zero initialisation): `make` followed by `copy`, and the like.
   Done (design/o2/07-make-copy.md): `runtime.makeslicecopy`, as gc. About a dozen such pairs in goopg; no measurable change.
8. [x] **Idioms of clearing** (1, idiom recognition): `for k := range m { delete(m, k) }` and loops that store zeros into slices with pointers.
   Done (design/o2/08-clear-idioms.md): both become `clear`; the loops that clear pages of goopg (8 KB of bytes) were not even made a `memset` before.
9. [-] **Polls in loops once per many rounds** (9, strip mining). Polls cost up to 1.5 % of the instructions of TPC-H on goopg.
   Dropped after measurement (design/o2/09-polls.md): the safe variants gain nothing measurable.
10. [x] **Recursive functions inlined into other functions** (11, limited inlining of recursive functions), for walks over trees.
    Done (design/o2/10-recursive-inlining.md): into other functions, not into themselves; gc 1.27 does both, LLVM neither. goopg: the same
    instructions.

## O3 What gc does and dyigo did not

From [survey/official-optimization-survey](survey/official-optimization-survey/README.md), ordered by the use expected for goopg, then
by cost. Each gets a design in [design/o3/](design/o3/) that an agent reviews before it is built.

1. [x] **`m[k] = append(m[k], v)` with one lookup** (survey 01 #4): one `mapassign` instead of `mapaccess1` and `mapassign`. 48 sites in goopg.
   Done (design/o3/01-map-append.md), in the lowering as gc; `pgbench -S` and TPC-H: the same instructions.
2. [x] **`x.f = append(x.f, v)` stores only the length** unless the slice grew (01 #37), without the barrier test then.
   Done (design/o3/02-append-in-place.md): the length only, the header before the elements as gc; goopg: the same instructions.
3. [-] **Objects just allocated are known to be zero** past their allocation (02 #17–18): no store and no barrier for `t.p = nil` after `new`.
   Dropped after review (design/o3/03-fresh-objects.md): the fast path stays the same; about nil to gain.
4. [x] **Caches of many entries for assertions to interfaces and type switches with interface cases** (01 #28–29), probed inline as gc does.
   Done for assertions and conversions (design/o3/04-assertion-caches.md), gc's `abi.TypeAssert` and `runtime.typeAssert`; the sites are
   roots of the collector. `pgbench -S`: `getitab` and `rtItab` from 0.7 % of the cycles to 0.08 %.
5. [-] **Static data through inlined calls** (01 #56b, 03 #33): `var ErrX = errors.New("x")` as static data, then constant (design/o2/03).
   Dropped after review (design/o3/05-static-inlined-init.md): read on error paths only; one L1 load per row at most.
6. [ ] **Closures called through a variable inlined** by dyigo's inliner (03 #1–3), before the escape analysis.
   Postponed after 8 to 10 (design/o3/06-closure-inlining.md, reviewed): the calls are already direct for LLVM; nothing hot in goopg.
7. [x] **Range-over-func iterators without allocations** (03, main finding): devirtualisation of func values after inlining.
   Done (design/o3/07-range-func-iterators.md): the inliner's components leave out comparisons of code pointers; `slices.Values`
   loops allocate nothing and fold. goopg: the same instructions, build time the same.
8. [x] **Facts about lengths for LLVM** (02 #1–4): `nuw`/`nsw`, `inbounds`, `!range` on lengths.
   Done (design/o3/08-length-facts.md): `!range` on loads of lengths, flags on slicing and appends. goopg: the same instructions.
9. [x] **Constant composite literals converted to interfaces** point at read-only data (01 #25).
   Done (design/o3/09-constant-literals-in-interfaces.md); nothing on the paths measured in goopg, for general programs.
10. [x] **Equality of interfaces without the interpreter**, rescoped from "`==` of large structs by generated functions" (01 #33) after
    review (design/o3/10-equal-functions.md): structs are about 0.1 % now, interfaces 0.37 %.
    Done: inline for values in the data word, the type's function otherwise; descriptors of interfaces get generated functions; lengths
    of all strings before their bytes. `pgbench -S`: `rt_iface_eq` gone from the profile, instructions 680 to 670 k per transaction.
11. [x] **Small ones** (survey item 13 and 14): `select` in inlinable functions, `make([]T, 0)`, `[]byte(a+b)`, `len([]rune(s))`, rotations
    with a variable count, `willreturn` on conversions, attributes of allocation results, unused global maps.
    Done in part (design/o3/11-small-ones.md): rotations with variable counts, `make([]T, 0)`, `len([]rune(s))`; the rest dropped after
    review. Nothing for goopg, as expected.
12. [-] **`move2heap`** (01 #43, 03 #22): stack arrays for slices built by appends that escape at the end. High cost.
    Postponed after review (design/o3/12-move2heap.md): the slices of this shape in goopg end with one element; nothing to gain.
13. [-] **Profile data for LLVM** (03 #39): only matters with a profile.
    Postponed: only with a profile, which is not measured.
14. [x] **Appends of a spread may use the array in the frame** (found while reviewing 12): `append(s, xs...)` onto an empty slice
    that does not escape, when the length fits, as single appends do.
    Done (design/o3/14-spread-appends-in-frame.md), also in memory of the caller. `pgbench -S`: 490 to 475 objects per transaction.

## O4 Open items of optimisation, then compatibility

The open items of the sections above that can be built, without those known to gain nothing (profile counts for LLVM: only with a
profile; kernels of the collector for AVX-512: not on Zen 3; O3 item 6: nothing hot in goopg), by expected use, then those of
compatibility with gc. Each gets a design in [design/o4/](design/o4/) that an agent reviews before it is built.

1. [-] **Hashes with AES** for maps and `maphash`, as gc's assembly (`internal/runtime/maps/memhash_amd64.s`): `memHashFallback` is
   1.2 % of the cycles of `pgbench -S`.
   Dropped after review (design/o4/01-aes-hashes.md): gc's AES hash costs the same per transaction; keys are short.
2. [x] **`crypto/sha256` and others with the instructions of the processor** (SHA-NI, AES-NI for `crypto/aes`).
   Step 1 done (design/o4/02-crypto-instructions.md): SHA-256 and SHA-1 with SHA-NI in the Rust runtime; 8 KiB: 393 to 2192 MB/s
   (gc 2342), SHA-1 878 to 2190 (gc 2478). Step 2 done (design/o4/02b-aes-gcm.md): AES, CTR and GCM with AES-NI and PCLMULQDQ; AES-GCM of 8 KiB 182 to
   4350 MB/s (gc 6700), CTR 6500 (gc 11150); `crypto/tls` prefers AES-GCM again. Open: interleaving as gc's assembly for the rest.
3. [-] **Devirtualisation by the flow of types** through fields and variables (`crates/inline/src/devirt.rs`).
   Dropped after review (design/o4/03-devirt-by-flow.md): all interface calls of goopg are under 1 % of `pgbench -S`, and the hot ones are
   trees that flow does not narrow. `MAX` of 4 candidates instead of 3, measured: the same instructions and cycles within the
   spread, 0.7 MB more code; not taken.
4. [x] **Results of allocation functions alias nothing** for LLVM (`allocate` in `crates/emit/src/barrier.rs`).
   Already done by O2 item 2 (commit 6367a5c): the results are `noalias nonnull`; `allockind` crashes LLVM 18.
5. [ ] **Compile time**: the inlining limits, and code generation from TIR in parallel.
   Step 1 done (design/o4/05-compile-time.md): the limit of text that LLVM compiles at once follows the available memory; goopg
   without a cache 138 to 100 s, peak memory 4.4 to 7.3 GB.
6. [x] **`fmt` allocates a third more than gc** in `BenchmarkScanRecursiveInt`.
   Solved meanwhile: 1592 allocations per operation in both, dyigo 15.6 ms against gc's 18.2.
7. [x] **R4: plain loads and stores that race** (design/o4/07-racy-accesses.md): a compiler barrier on the back edge of loops without
   post statement, so that waits for a variable that another goroutine sets end, as with gc (tests/diff/busywait.go). goopg the same.
8. [ ] **Compatibility** (design/o4/08-compatibility.md, reviewed; A to E in order, F to H assessed). [x] A: recover through
   method values, interface method expressions and promoted interface methods (`Stmt::Forward`; tests/diff/recover_forward.go).
   [x] B: `print` writes to `g.writebuf`, and values of the runtime's type `quoted` print quoted (TestHexdumper, TestPrintQuoted).
   [x] C: nothing to do. Also: only the first thread reports a fatal error (a deadlock was reported twice once).
   [x] D: CPU profiles (crates/rt/src/cpuprof.rs, overlay/runtime/cpuprof_dyigo.go): timers per thread and of the process, SIGPROF
   walks frame pointers into a ring in a Go global, the reader moves samples into the official profBuf; runtime/pprof's CPU tests
   (with MultithreadMagnitude, Label, Inlining), the cgo tests with profiles, net/http/pprof. Not: TestLabelSystemstack (expects gc's
   runtime.systemstack frame; skipped in ck2, it takes 7 minutes), TestCgoPprofPIE (no -buildmode=pie).
   [x] E: contention of the runtime's locks in the mutex profile, blamed on the M that releases the lock as gc does, and in
   /sync/mutex/wait/total (crates/rt/src/lock.rs; TestRuntimeLockMetricsAndProfile). Open: F to H (assessed, need designs).
   Originally: method values and method expressions forward the recover handshake; `print` honours `g.writebuf`; frames of
   inlined calls in heap profiles; profiles of contention of the runtime's locks; CPU profiles and the execution tracer; the rest of cgo
   (`SetCgoTraceback`, `c-archive`, `c-shared`); DWARF.

## B1 Comparison with gc on golang/benchmarks

Requested: the suites sweet and bent of golang/benchmarks, gc go1.27.4 with `GOAMD64=v3` against dyigo, a report in English under
[analysis/perf/](analysis/perf/) with commits and the environment (no personal or sensitive details). Work on O4 is paused for it.

1. [x] Fetch golang/benchmarks outside the tree (`target/gobench`, commit a599e56), read how sweet and bent build and run.
2. [x] bent: fetch the modules of its benchmarks with gc; build the test binaries with gc (`GOAMD64=v3`) and with dyigo; list what
   dyigo cannot build and why. 47 suites of `benchmarks-100.toml`: gc builds 47, dyigo 39 after two fixes (requirements of
   dependencies' go.mod files for their tests, minimal version selection with pruning; import paths ending in "/"); the other
   8 need assembly of their packages (wazero, snappy, siphash, gnark-crypto, klauspost/compress). Script:
   analysis/perf/scripts/bent.py.
3. [x] bent: run both alternately on a quiet machine, several rounds; compare with benchstat. 6 rounds, 60 benchmarks built by both:
   time geomean dyigo/gc 0.832, 47 faster by more than 5 %, 6 slower (uuid.New 5.8x: crypto/rand without vgetrandom;
   ECDH P-256 2.1x: no assembly; reflect calls in goawk 1.31x; go-metrics histogram 1.34x). dyigo prints "cpu: ... @ N MHz",
   unlike gc: fixed (`internal/cpu.Name`). Data in analysis/perf/data/bent.
4. [x] sweet: fetch its assets; build its programs with both compilers (sweet builds with a toolchain; dyigo needs its own way in).
   A GOROOT whose `go build` is dyigo (analysis/perf/scripts/dyigo-goroot-go.sh). dyigo now sets the tag `noasm` as well as
   `purego`, which klauspost/compress and snappy honour. Built and run by both: biogo-igor, biogo-krishna, bleve-index, etcd,
   gopher-lua, markdown. Not: tile38 (geohash has assembly without alternative), esbuild (its setup with yarn fails here, for
   gc as well), go-build (measures gc's own toolchain), gvisor (needs root), cockroachdb (not attempted).
5. [x] sweet: run both, several rounds; compare. 6 runs; time geomean 1.03 (markdown 0.83, gopher-lua 0.95, biogo-igor 1.59 with
   `memmove` at 30 %), peak RSS 1.39. bent re-run with one run per pattern (the first run grouped patterns and lost sub-benchmarks):
   85 benchmarks, time 0.80, 67 faster, 7 slower.
6. [x] Report in analysis/perf/: method, environment, commits, results, failures, observations; review by an agent; commit.
7. [x] Follow-up from the report: [x] LLVM 18 crashed in its pass of implicit checks of nil (alias analysis of a memory operand
   without value) on modules of go-sql-driver/mysql and hugo: each module is now compiled in a process of its own and, after a crash,
   again without implicit checks (`compile_apart`); functions from which frame barriers were dropped keep explicit checks. Turning
   the pass off everywhere would cost 1.2 % of the instructions of `pgbench -S`. Cold build of goopg 93 s, peak memory 4.1 GB
   instead of 7.3. [x] Packages outside the standard library are built without the tags `purego` and `noasm`, so with their
   assembly as with gc (klauspost/compress, snappy, xxhash, x/crypto pass their tests); `DYIGO_PUREGO=1` restores them. [x] `crypto/rand` reads through the vDSO's getrandom
   (crates/rt/src/getrandom.rs, a state per thread): 164 ns per 16-byte read, as gc (167 ns). [x] biogo-igor (1.59 → 0.86): glibc's `rep movsb` runs at 4 GB/s on Zen 3
   when the destination is 8 to 24 bytes past the source modulo 64; copies of 2 KiB to 512 KiB use an AVX2 loop
   (crates/rt/src/memmove.rs). And calls of nosplit functions are no safe points (`gc-leaf-function`): a loop that only copied
   kept a collection in its mark phase for seconds. [x] `reflect.Value.Call`: 564 → 107 ns (gc 200 ns); `reflect.Value.call`
   kept every variable in memory because it calls runtime.GC under `callGC`, which only reflect's tests set. [x] P-256 with gc's
   assembly: the rule `asm` of overlay/MANIFEST assembles a package of the standard library (crypto/internal/fips140/nistec) without
   the tag purego; key generation and ECDH 108 → 62 µs (gc 53). [x] bent and sweet again (analysis/perf, "Second run"): bent
   99 benchmarks of all 47 suites, time 0.815; sweet 8 benchmarks of 7 programs with tile38, time 0.947, peak RSS 1.20 (was 1.39).
8. [ ] After the second run: assembly or the Go version per package (xxhash's DigestBytes/100B 25.7 ns with its assembly, 3.9 ns with
   its Go version, gc 16.4); go-metrics Histogram (1.34); the rest of P-256 in ecies (1.18); memory per goroutine (etcd 1.5).

## O5 Techniques of the catalogue (design/go-appricable-optimization-methods.md, sections 1 to 11)

Asked on 2026-12-17: ten techniques of sections 1 to 11 that dyigo lacks, that LLVM does not do from dyigo's IR, and whose benefit is
worth the cost, in this order. Chosen with an agent's survey of the code and probes. LLVM's interprocedural passes only reach functions
of internal linkage, about a fifth of all; other modules see the rest as declarations with nothing but `nounwind`. Each gets a design in
[design/o5/](design/o5/) that an agent reviews before it is built.

1. [x] **Attributes of functions for other modules** (11, attribute inference, side-effect analysis)
   (design/o5/01-function-attributes.md). After review: calls that only panic are `memory(read) noreturn cold`, so that LLVM infers
   `memory(read)` and the like for functions with checks (before, every function with a check wrote all memory); two calls of a
   checked reader merge. The analysis on TIR for declarations is not built: the frequent callees would gain nothing. goopg the same.
2. [x] **Cold paths cheap for the inliner** (11, partial inlining) (design/o5/02-cold-paths.md, reviewed): branches that end in a
   panic or return a non-nil error count at most 16; nothing is inlined into them. goopg: 193 more functions inlinable, text 0.5 %
   smaller, `pgbench -S` 0.5 % fewer instructions, TPC-H 0.97.
3. [x] **Closures called through a variable inlined** before the escape analysis (1, closure simplification; O3 item 6)
   (design/o5/03-closure-inlining.md, reviewed). Narrow version: closures that allocate, called once (twice with loop versions);
   what they allocate for the caller stays on the stack, as with gc. goopg: 100 closures inlined, the same speed.
4. [x] **Non-nil arguments after calls** (6 and 10, redundant nil-check elimination) (design/o5/04-non-nil-parameters.md, reviewed:
   the original design, non-nil parameters for all callers with LLVM `nonnull`, was unsound and of little use). Built instead: after a
   call of a function that dereferences a parameter first, the argument variable needs no check. goopg: 215 checks fewer, the same speed.
5. [x] **Interprocedural constant propagation** (11) (design/o5/05, reviewed): parameters of functions with only known callers
   (`tir::callers::known_callers`) that every caller sets to the same literal. Constant results not built (unsound as designed, and
   few static calls). goopg: 291 parameters, the same speed.
6. [x] **Dead arguments** (7 and 11) (design/o5/06, reviewed): signatures stay; callers pass zero for the 1 105 parameters that are
   never read, so that LLVM drops what computes them. Text 18 KB smaller.
7. [-] **Pointer arguments as scalars** (11) (design/o5/07, reviewed): 491 calls pass `&local` on goopg, each saving a few loads. Not
   built; replaced by item 11.
8. [-] **Results written into their destination** (2) (design/o5/08, reviewed): aliasing, barriers and panics make the general case
   unsafe; `return f()` with large results is 47 sites. Not built; another item after 9 and 10.
9. [x] **Buffers reused in loops** (9) (design/o5/09, reviewed): narrowed after review; the heap fallback of a `Stack` `make`
   that is too large for the frame keeps its array in the frame and reuses it, cleared (3 allocations instead of 10 071 in a
   micro-benchmark; goopg neutral).
10. [ ] **One lookup for "insert if absent"** in maps (6, redundancy elimination): `if _, ok := m[k]; !ok { m[k] = v }` and the like.
11. [ ] **Function specialization** (11) in place of 7: clones of a function for calls with a literal argument that the callee branches
    on (3 529 static calls of 548 functions on goopg), so that the branch folds.

## S1 Goroutine stacks

Analysis and options in [analysis/reduce-goroutine-stack](analysis/reduce-goroutine-stack/README.md).

1. [x] O3: slots of 512 KiB, four per 2 MiB window (page tables 5 → 1 KiB per goroutine); a function whose frame does not fit
   runs on an overflow segment (`__morestack`, `rt_unsplit`); segments below all slots. Callers that cannot switch (polls in
   functions without checks, Go assembly) may use the slot down to 64 KiB above its end. Checks: ck2, runtime tests, goopg, etcd.
2. [x] O1: at collections, give back memory below the stack pointer of stopped goroutines whose stacks were deep once, and
   segments they have left; only goroutines that have not run since the previous collection. RSS after a burst of 100 KiB: 97 →
   21 KiB per goroutine. Open: `tests/diff/gcoff.go` fails in about one of five runs under load (before O1 as well).
3. [ ] O2 (free slots of dead goroutines: whole windows, PT_RECLAIM) does not fit slots that share windows; reconsider.

## A1 Go assembly in packages outside the standard library

Designed in [design/goasm/](design/goasm/README.md), reviewed; not started. gc's assembler (from the oracle toolchain) and a converter
of its objects to ELF, ABI0 wrappers and entries, the stack checks against dyigo's `g`. Phases (design/goasm/05):

0. [x] Verify assumptions: gc's prologue against `rt_tls_g` (growth past 64 KiB, preemption), alignment of `DATA` tables.
   Done with phase 4 (tests/goasm/stack: the check of the assembly grows the stack through `rt_goasm_morestack`).
1. [x] Converter `crates/goobj`: reader of go1.27.4 objects, ELF writer, names, relocations, sections. Checked on a sample and on
   the assembly of crypto/sha256, sha512, aes/gcm, nistec and math/big. DWARF units for names: with phase 4.
2. [x] Build path: `.s` files in the loader, symbol ABIs, bodyless functions defined in assembly, the assembler in the driver, cache.
3. [x] Calls into assembly: ABI0 layout (a struct with a `[0]uint64` before the results), wrappers in TIR, a thunk per function.
4. [x] Runtime entries and stack checks: `memmove`, `morestack_noctxt`, `morestack`, the TLS relocation. Faults in assembly
   panic as with gc; tracebacks name the Go declaration (no DWARF for assembly; not needed so far).
5. [x] Calls from assembly: ABI0 entries, package variables used by assembly (tests/goasm/callback), `go_asm.h` (tests/goasm/header).
6. [x] Real packages: the tests of klauspost/cpuid/v2, twmb/murmur3, mmcloughlin/geohash, zeebo/xxh3, minio/sha256-simd,
   minio/md5-simd, dchest/siphash, klauspost/reedsolomon, minio/simdjson-go, gnark-crypto bls12-381 fp and fptower, wazero (root,
   wazevo, spectest v1) pass under dyigo. bent's wazero, hugo_helpers, ethereum_ethash and ethereum_trie and sweet's tile38 now build
   and run; hugo_hugolib and minio stop at an older crash of LLVM (B1 item 7). Not done: the standard library's own assembly as a
   conformance test, since it uses ABIInternal and the runtime's internals, outside the scope of ABI0 packages.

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
- [ ] CPU profiles; execution tracer; `faketime` (`overlay/runtime/mprof_dyigo.go`, `trace.go`)
- [ ] A conservative scan can keep garbage: see the list of causes in design/04

## G1 goopg compiles and runs

The first large target, see [design/00](design/00-overview.md). Comes before the rest of M4 and M5.

- [x] Modules: `require`, `replace` and `vendor` of `go.mod`, module cache
- [x] Assembly of `golang.org/x/sys/unix`, `x/sys/cpu`; pure-Go variants of `crypto/*`
- [x] `cmd/goopg` builds (1:56 min cold; gc 0:42)
- [ ] Benchmark against gc with profiles: the 22 queries of TPC-H at SF=1 (pgbench is I/O bound)
- [x] `initdb`, start, queries, recovery after a kill; pgbench
- [ ] Its tests against the binary

## M6 GC port

**State of the checks.** Merged as 344b151 on 2026-12-14 before all checks were done, at the user's request. Since then:

| Check | On | Result |
|---|---|---|
| `test/` | 344b151 | 2422 pass, 2 fail (`issue32477.go`, `issue46725.go`: conservative stacks); ratchet holds |
| 3000 starts of a small program | 344b151 | no crash (before `860fdcf` about 1 % crashed) |
| `cargo test --workspace`, `test/` | after the fixes below | pass; 2422 of 2734, ratchet holds |
| 1018 `run` tests with a collection at every allocation, `gccheckmark`, `clobberfree` | branch, `ec0bea1` | all pass |
| Library ratchet, types2 data | branch, `ec0bea1` | no regressions; merged tree not yet |
| Barrier matrix `tests/gc/run.sh`, 20 lines | branch, `ec0bea1` | 17 pass, `gcstoptheworld=1` on 4 processors over the time limit (slow), 2 not finished. That mode moves almost nothing in 0.05 s, so it shows little |
| goopg, TPC-H, 22 queries | 344b151 | same results as gc |

**A rare crash, found and fixed.** `tests/diff/bigresults.go` crashed in 1 of 140 runs with a collection at every allocation:
a write barrier ran while the buffer of the barriers was flushed (`wbBufFlush1`, `getempty`, `fixalloc.alloc`, `recordspan`). gc writes
only the length for `s = s[:n]`, we also wrote the pointer, with a barrier (`store_resliced` in `crates/emit/src/stmt.rs`). After the fix: 84,000
runs without a crash. Two more barriers of this kind were found by `tools/check-barriers.py`, which does what the oracle's compiler
does for `//go:nowritebarrierrec`; CI runs it.

**Speed.** Instructions in user mode for 8 queries of TPC-H without parallel workers, GOGC=100, geometric mean relative to gc:
a copy of gc's binary 1.00, M5 0.88, M6 0.91. Cycles and elapsed times were useless on the loaded machine: the copy of gc's binary
had 0.67 of its cycles, and 0.78 of its time. An earlier figure of 1.44 for the elapsed time of M6 was such noise. One run had a higher peak of memory than gc
(3.1 against 2.3 GB for Q1, Q3, Q6); open.


The allocator and the collector are the oracle's own files, compiled; see [design/04](design/04-runtime.md), "Allocator and
collector", for the decision, the deviations and the checks. No tuning for goopg or any other program; TPC-H only
checks the result.

- [x] Size classes, mheap, mcentral, mcache, heap bitmaps
- [x] Write barriers on every path, and a test for each (`tests/gc`)
- [x] Concurrent mark, assists, pacer
- [x] Background sweep, scavenger, `GOMEMLIMIT`, metrics, `gctrace`
- [x] Green Tea
- [x] Finalizers, cleanups, weak pointers, memory, block and mutex profiles, heap dumps
- [x] Runtime GC tests

Open items:

- [ ] Risk R1: addresses behind the end of an object in code without loops (`crates/llvm/src/keep.rs`). `tests/gc/ends.go`
      also passes without that pass: no program is known that fails without it
- [ ] Tests that fail because stacks are scanned conservatively: `fixedbugs/issue32477.go`, `fixedbugs/issue46725.go`,
      `TestUserArenaClearsPointerBits`, `TestPhysicalMemoryUtilization`, parts of `TestGoroutineLeakProfile`
- [ ] `print` ignores `g.writebuf`, so `hexdump_test.go` is not in the list
- [ ] The kernels of `internal/runtime/gc/scan` for AVX-512
- [ ] `rangegen.go` exceeds the time limit on this branch, whose base lacks the limit for inlining of commit c41ddb5; with
      master merged it compiles as fast as there
- [ ] Frames of inlined calls have large virtual addresses, which makes heap profiles in text form differ from gc's in
      offsets and columns (`TestMemoryProfiler` of runtime/pprof; counts, sizes and lines are right)
- [ ] No profile of contention of the runtime's own locks (`TestRuntimeLockMetricsAndProfile` is skipped)
- [ ] `freeStackSpans` returns up to 4096 stacks at the end of a cycle, which takes some milliseconds of one thread

## M7 cgo and tools

- [ ] Export data, so that packages can be checked and lowered separately (needed by
      the `compile` tool protocol)
- [x] cgo in the standard library (`net`, `os/user`): `overlay/MANIFEST` permits their files that import "C"; ten tests of cgo
      now pass (`TestCgoLookup*`, `TestForceCgoDNS`, ...), seven of os/user's pure Go implementation are not built any more,
      as with gc. `CGO_ENABLED=0` and the tags `netgo`, `osusergo` select the Go implementations.
      (`fixedbugs/issue9110.go`, which sleeps 1 ms between steps, failed once in that check under load and passed when
      repeated, 48 times in parallel as well.)
- [ ] SWIG
- [x] cgo contract: forwarding of signals to handlers of C installed before the runtime (`sigfwdgo`, `dieFromSignal`),
      `SetCgoTraceback` (context of callbacks, C frames in `Callers` and `CallersFrames`, C frames in crashes): TestCgoSigfwd,
      TestCatchPanic, TestCgoCrashTraceback and TestCgoTracebackContext pass. Of `crash_cgo_test.go` these still fail:
      those that need CPU profiles (TestCgoPprof*, TestCgoCCodeSIGPROF, TestCgoTracebackContextProfile, TestCgoCallbackPprof)
      and TestCgoCallbackX15 (gc's register use).
- [ ] `runtime/cgo/*.c` compiled from the official tree; library modes
- [ ] Cache for the output of cgo and C compilers; inspection of linker inputs as in `cmd/go`
- [ ] `c-archive`, `c-shared`
- [ ] Official cgo tests; header and layout comparison
- [ ] Compile `cmd/cgo` and `cmd/go` with dyigo; `compile`/`link` tool protocol

## M8 Completion

- [ ] Decide on user packages containing Go assembly
- [ ] Every test in scope passes or has a written reason
- [ ] Large third-party programs
