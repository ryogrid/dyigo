# O4.7 Plain loads and stores that race (risk R4)

Status: reviewed; built in the narrow form the review proposed (see "Review"). Item 7 of "O4" in TODO.md; risk R4 of design/00-overview.md.

## Now

Every load and store of Go code is a plain LLVM access (`Emit::load`, `Emit::store`), except those of `sync/atomic` and the runtime's
atomics. In LLVM's memory model, a plain load that races with a store reads `undef` (and two racing stores are fine, but the read is not);
and LLVM may assume that memory not written by the thread does not change between two plain loads: it hoists loads out of loops (LICM),
merges two loads into one, or splits one load into two (rematerialisation under register pressure).

Go's memory model says more for racy programs: a read of a word-sized or smaller memory location observes a value actually written to it
(no out-of-thin-air values, no torn words), and implementations must not introduce reads or writes the program does not contain; programs
with races may produce wrong results, but each word access behaves as a single access. gc compiles each access in the source into one
machine access, and does not hoist loads out of loops (its SSA treats memory as a value threaded through stores and calls, and LICM of
loads is limited).

So programs that gc runs as their authors intended may not under dyigo: busy waits on a plain flag (`for !done {}`), double-checked
initialisation without atomics, counters read racily for statistics. A load split in two could also make a bounds check see another
length than the access, breaking memory safety where gc is only wrong.

## Options

1. `load atomic unordered` / `store atomic unordered` for word-sized and smaller accesses to memory that may be shared (heap, globals,
   memory reached through pointers; not the frame's own variables that do not escape). `unordered` forbids tearing, splitting and
   out-of-thin-air values but allows most reordering and merging; LLVM does not vectorise such loads and some passes treat them
   conservatively. It does not stop LICM from hoisting a load out of a loop without stores and calls, which is allowed for unordered.
2. In addition, for loops without calls: a compiler barrier (`asm sideeffect ""` with memory clobber) on the back edge, or `monotonic`
   loads, which LLVM does not hoist. Only where no poll exists already: polls are calls.
3. Nothing in general, only the forms that matter: loops that read memory and contain no stores, calls or polls.

## Questions for the review

What does gc guarantee in practice for each case (hoisting, merging, splitting of loads)? What does dyigo produce today for `for !done {}`
(the poll on the back edge is a call; is the load still hoisted)? Which option keeps the speed of loops over slices (vectorisation)? Cost
in instructions on goopg.

## Review

An agent tested the cases with dyigo and gc. (a) `for !done {}` on a global, a field, or through an inlined method: dyigo loads the flag
once before the loop and spins forever; gc reloads it each round (its LICM never hoists values that take memory, `ssa/licm.go`). The polls
do not help: place-safepoints runs after LICM, and the poll's asm has no memory clobber. With a store in the body the load is still
hoisted; only a real call reloads. (b) a racy counter read in a loop is read once: allowed by Go's memory model. (c) double-checked
initialisation behaves as with gc (the lock is a `cmpxchg`). (d) slice headers read racily: torn as with gc, but LLVM neither splits nor
reloads loads in practice, so no hole beyond gc's.

Option 1 (`unordered`) does not stop LICM and loses vectorisation; option 3 (`monotonic` for conditions) loses vectorisation as well.
**Built:** a compiler barrier (`asm sideeffect "" ~{memory}`, no instruction) on the back edge of loops without a post statement (`for
cond {}` and `for {}`), after inlining on TIR; loops over ranges and with three clauses, where vectorisation matters, are untouched. The
memory model allows the rest. Checked: the poll stays, the flag is read each round, the waits end.
