# O5.9 Buffers reused in loops

Status: built, in the narrow form that the review proposed. Item 9 of "O5" in TODO.md. Catalogue section 9: in-loop allocation
hoisting.

## The first design, and why it was dropped

**What it proposed.** The first version proposed reusing heap `make`s inside loops whose sizes do not change from one iteration to
the next. It assumed that escape analysis puts a `make` of variable size above 128 bytes on the heap even when it does not escape.

**What the review found.** The assumption was wrong:
- **Escape analysis** (`decide` in crates/escape) gives every `make` that does not escape `Storage::Stack`, whatever its size.
- **The 128-byte limit** (`MAX_VARIABLE`) is applied later, in emission (`make_slice` in crates/emit/src/stmt.rs). A 128-byte array
  in the frame is used when the capacity fits, and `runtime.makeslice` is called otherwise.
- **Escape analysis also accounts for loop depth**, as gc does. A `make` in a loop whose slice outlives the iteration (kept in an
  outer variable, carried to the next iteration, stored through a pointer) is already `Heap`.

So the 162 heap `make`s that were counted are the ones that must not be reused. Inside a loop, `Stack` already means "does not outlive
the iteration": the frame array is reused today.

## Design (built)

**Where.** Only the fallback of `make_slice` changes, for `Stack` storage, a capacity that is not constant, and elements without
pointers.

**How.**
- A hidden slot in the frame, `{ptr, i64}`, is set to zero at entry. It keeps the last array that the fallback got from the heap
  and its capacity.
- If the new capacity fits the cached one (and `len <= cap`), the cached array is cleared for `cap` elements and used.
- Otherwise `makeslice` is called (it also panics for bad sizes, as before) and its result is cached.

**Why it is safe.** It rests on the same guarantee as the frame array: a `Stack` slice is not used after the next evaluation of the
same `make`.

**What it does not cover.**
- **Elements with pointers.** A reused array would keep old objects alive until the function returns.
- **Constant capacities above the frame room.** Those panic in the fallback or never reach it.

**What it saves.** A `makeslice` per evaluation after the first, at the cost of a `memclr` of the same size. The array lives until the
function returns: it is not freed earlier than before, only reused.

## Measures
- **Micro-benchmark.** A loop that makes a 1 000-byte buffer of variable size 10 000 times makes 3 allocations instead of 10 071
  (gc: 10 071). Results are the same as gc's.
- **tests/diff/makeloop.go.** Capacities that grow (the cache is replaced) and shrink (it is reused and cleared). The output is the
  same as gc's at -O0 and optimized, and under GC stress.
- **ck2.** Passes, except the known `fixedbugs/issue32477.go` under stress.
- **goopg.** `pgbench -S` 654 → 655 k instructions and 1 010 → 1 003 k cycles per transaction: within the noise. TPC-H geometric
  means 1.00 and 0.93 in the two runs. goopg has few such sites; the gain is for programs that build large temporary buffers in
  loops.
