# Optimisations of the official compiler that dyigo lacks

A survey of gc (go1.27.4, `reference/go/src/cmd/compile` and `cmd/link`) against dyigo at commit 08461da, with the work of TODO.md "O2
Optimisations at the level of Go" item 10 (recursive inlining) in progress. The question: which optimisations of gc dyigo does not have
and could have, given that its back end is LLVM 18 (which does much of what gc's SSA back end does, but knows nothing of Go's
semantics, its runtime or its allocations).

Three agents surveyed one area each, reading both code bases and compiling small test programs with `dyigo emit-llvm` and with an
installed go1.26.8 (`-gcflags=-m`, `-d=ssa/check_bce`); the reference tree has no built `go` of 1.27. The detailed reports, each a table
with what gc does, whether dyigo has it (or LLVM does it from dyigo's IR), and cost and benefit:

- [01-walk-and-lowering.md](01-walk-and-lowering.md): walk, order, staticinit, the forms that ssagen chooses, intrinsics, type algorithms,
  and the fast paths of the runtime that the compiler aims at; about 60 items.
- [02-ssa-back-end.md](02-ssa-back-end.md): the Go-specific parts of the SSA back end (prove, nil checks, rewrite rules, write barriers,
  memory combining); 35 items.
- [03-interprocedural-and-linker.md](03-interprocedural-and-linker.md): inlining, devirtualisation, escape analysis, loop variables,
  range-over-func, static initialisation, PGO, and the linker; 40 items.

## Overall

Most of what gc does is there, done by dyigo itself or by LLVM from the IR that dyigo emits; in several places dyigo goes further
(escape summaries through interface calls, memory of the caller for results, stores through pointers, devirtualisation with up to three
targets, read-only slice literals, variable-size `make` on the
stack up to 128 bytes, the second version of loops without checks, removal of checks that gc keeps, as in `s[len(s)-1-i]`). At
parity, not beyond: `[]byte(s)` without a copy when it is not modified (gc ≥ 1.22 does it too), `m[k] op= v` as one lookup.

The gaps are below, ordered by benefit for the cost, with a column for their relevance to goopg, the first program that dyigo serves.
"01 #4" means row 4 of report 01.

## Gaps worth closing

| # | Gap | Report | Cost | Benefit | goopg |
|---|---|---|---|---|---|
| 1 | **Range-over-func iterators allocate.** `for v := range slices.Values(s)` makes 4 heap allocations per loop in dyigo, none in gc. Devirtualisation of func values runs before inlining and joins the iterator and the loop body into one component, which the inliner then refuses. It happens when at most two functions of the yield type have their address taken in the program and one is small or hot; otherwise the loop body stays an indirect call per element, which item 2 is about. Fix: devirtualise func values after inlining, or keep its comparisons out of the components | 03, main finding | low | high, for code with Go 1.23 iterators | low: 7 such loops, mostly tests and configuration |
| 2 | **Closures called through a variable are not inlined** by dyigo's inliner (gc does, with twice the budget, 800 for a closure called once); only LLVM inlines them, after the escape analysis | 03 #1–3 | medium | high | medium |
| 3 | **`m[k] = append(m[k], v)`** looks the key up twice (`mapaccess1`, then `mapassign`); gc does one `mapassign` | 01 #4 | low | medium | high: 48 sites |
| 4 | **Assertions to interfaces and type switches with interface cases** keep a cache of one entry per site, one lookup per case; gc probes a cache of many entries inline and calls `typeAssert`/`interfaceSwitch` only on a miss. Sites that see many types (fmt) miss mostly | 01 #28–29 | low–medium | medium | medium (fmt, error handling) |
| 5 | **`var ErrX = errors.New("x")`** and similar initialisations through inlined calls are built in `init` on the heap; gc makes them static data (`staticAssignInlinedCall`), which design/o2/03 (read-only globals) would then also make constants, so that `err == ErrX` could fold | 01 #56b, 03 #33 | medium | medium | medium: about 113 |
| 6 | **Facts about lengths for LLVM**: `0 ≤ len ≤ cap`, no overflow in the arithmetic of slicing and `append` (`nuw`/`nsw`, `inbounds` on the element address of `append`, `!range` on loads of lengths). gc's prove uses them; LLVM does not know them | 02 #1–4 | low | low–medium | low–medium |
| 7 | **`x.f = append(x.f, v)`** stores pointer, length and capacity behind a barrier test each time; gc stores only the length unless the slice grew | 01 #37 | low–medium | low–medium | medium |
| 8 | **Objects just allocated are known to be zero** only for literals: after `t := new(T)`, a later `t.p = nil` still has a store and a barrier | 02 #17–18 | low–medium | low–medium | medium |
| 9 | **`==` of large structs** interprets the type descriptor at run time; gc calls a generated function. (`==` of interfaces with a constant type on one side is already a pointer compare, as in gc; two interface variables, as in `err == io.EOF`, call the runtime in both compilers, and an inline test would go beyond gc) | 01 #33, 02 #24 | low | low–medium | low |
| 10 | **A constant struct literal converted to an interface** allocates; gc points at read-only data | 01 #25 | low | low–medium | low–medium |
| 11 | **`move2heap`** (gc 1.26): a slice built by appends that only escapes at the end keeps its intermediate arrays on the stack | 01 #43, 03 #22 | high | medium | medium (growth of slices is 10 % of goopg's heap objects) |
| 12 | **No profile data for LLVM** (branch weights from PGO reach only some branches; no function entry counts, no alignment of hot loops) | 03 #39 | medium | medium with PGO | none without a profile |
| 13 | Small ones: functions with `select` are not inlined; unused global maps are built at start-up; methods are kept for any matching interface, not only reachable calls; `[]byte(a+b)` copies twice; `len([]rune(s))` builds the slice; `make([]T, 0)` calls the runtime; `bits.RotateLeft` with a variable count stays shifts (confirmed in the assembly) | 01 #12, #17, #57b; 02 #22; 03 #34, #36 | low each | low each | low |
| 14 | Beyond gc, cheap: `willreturn` on `convT*` (an unused conversion stays), `align`/`dereferenceable` on results of allocations, `nonnull` on `mapassign` | 02 notes | low | low | low |

## Not needed

gc's generic SSA passes (CSE, DCE, phi optimisation, fusing blocks, scheduling, register allocation and the like) are done by LLVM, as
are jump tables for integer switches, lookup tables for switches that return constants, and the expansion of short constant
comparisons. Experiments of gc that are off by default (`inlheur`, freeing old slice buffers, SIMD inlining credits) are left out.
`deadlocals` changes nothing for dyigo's escape analysis.

## Caveats

The test programs of the survey were not kept; the reports name the functions and forms they used. Where a report compares with gc, it
compared with go1.26.8 for lack of a built 1.27; the items were checked against the 1.27.4 sources, but walk, ssagen and prove changed by
several hundred lines between 1.26 and 1.27, so behaviour new in 1.27 may be missed. Not covered: `cmd/compile/internal/midway` (new in
1.27, multiple versions of SIMD code); the resolution of func variables with several targets in the escape analysis of 1.27, which dyigo
has (`held` in crates/escape/src/lib.rs).

The survey was reviewed by an agent, which checked the gaps of the table with probes of its own. It corrected two claims of the first version:
gc does not compare `err == io.EOF` without a call, and `[]byte(s)` without a copy is parity, not beyond gc.
