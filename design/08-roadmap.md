# 08. Roadmap

Each milestone produces something that runs, and has a measurable exit criterion.

| M | Name | Content | Exit criterion |
|---|---|---|---|
| M0 | Foundation | Repository, licence, design, review | Documents reviewed |
| M1 | Walking skeleton | All crates end to end for a subset: functions, control flow, basic types, strings, slices, maps, structs, pointers, closures, methods, interfaces, goroutines, channels, defer/panic, GC | Sample programs match the official toolchain; first ratchet list from `test/` |
| M2 | Full language | Port of syntax and types2, TIR, static initialisation, generics, all statements, package initialisation, multiple packages | >= 95% of applicable no-import `run` tests; >= 90% of `internal/types/testdata` and of `errorcheck` tests without gc-specific flags; >= 95% of `compile` tests |
| M3 | Standard library | Descriptors, reflect, overlay, PC-line table, timers, semaphores, finalizers, coroutines, object cache, `fmt`, `testing` | All `run` tests importing only `fmt`, `os`, `strings`, `reflect`, `errors`; stdlib group 1-5 tests |
| M4 | Quality of code | Escape analysis, bounds check elimination, DWARF, `net`, `crypto/*`, `net/http` | Benchmarks recorded against gc; `net/http` serves requests; tests of these packages |
| M5 | Scheduler port | Stop-the-world and root interface, G/M/P, reserved stacks, cooperative preemption, netpoll, timers; prototype GC moved onto it | 1M parked goroutines within 8 GB; runtime scheduler and channel tests |
| M6 | GC port | Allocator, concurrent mark and sweep, pacer, Green Tea | Runtime GC tests, GC stress clean, pause times recorded |
| M7 | cgo and tools | cgo, c-archive, c-shared; dyigo compiles `cmd/cgo` and `cmd/go` | Official cgo tests; `cmd/go` drives dyigo |
| M8 | Completion | Remaining failures, assembly decision, self-check on large programs | Every test in scope passes or has a written reason |

M4 and M5 run **in parallel** after M3: M4 changes the compiler (`crates/lower`,
`crates/emit`), M5 the runtime (`crates/rt`, `overlay/runtime`). They meet in the function
prologue and loop back-edges (stack checks, preemption polls), which belong to M5,
and in what escape analysis puts on stacks, which the collector scans
conservatively in any case.

A **minimal cgo path** (calling a C function, no callbacks) is
tried at the end of M3, because it validates D9 early; its cost was small while
`cgocall` could simply call C on the thread's own stack.

**Priority** (decided after M3): M4 and M5 are merged when they work, even where targets are not
reached; `TODO.md` says how to resume. Then goopg has to compile and run (modules, crypto,
`golang.org/x/sys/unix`), and M6 follows, as a port with the logic of the official collector and
without tuning for particular programs. Generated code is measured with TPC-H on goopg.

## Way of working

1. Take the first unchecked item in `TODO.md`. Split it if it exceeds a day.
2. Read the oracle's implementation of the feature before writing ours. Name the
   source file in a comment when code is a port.
3. Find the official tests covering it; make them pass; extend the ratchet.
4. Run the complete ratchet, tick the item, record the pass count.
5. A deviation from these documents is written into them in the same commit.

Unimplemented language features fail at compile time with their position. Missing
*checks* cannot announce themselves; they are found by the `errorcheck` suite.
