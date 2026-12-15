# O3.12 Slices built on the stack and moved to the heap when they escape (move2heap)

Status: postponed after review: nothing to gain for goopg (see "Review"). Item 12 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 01 #43,
03 #22.

## Now

`append` to a slice whose backing store does not escape can take its first array from the frame (`Emit::append`, `MAX_FIRST` = 32
bytes, once per site). A slice that is built by appends and then returned, stored or passed to a function that keeps it escapes, so every
array it grows through is on the heap; all but the last are garbage at once.

gc 1.26 (cmd/compile/internal/slice, `move2heap`): a slice variable is *exclusive* while it is the only reference to a backing store in
the frame. Operations that keep exclusivity (`s = append(s, …)`, `s = s[i:j]`, `s[i]`, `len`, `cap`, `range`, passing to a parameter
that does not escape) are whitelisted; before any other use of `s` (return, assignment to another variable, store, escaping call) the
compiler inserts `s = move2heap(s)`, which copies the store to the heap if it lies in the frame. The appends can then use the frame.

## Idea

In dyigo, after inlining and before the escape analysis (crates/escape), for each local slice variable `s` of a function that is not
address-taken, not captured, and whose every use is either whitelisted or an *exit* (any other use):

- insert `Stmt::MoveToHeap(s)` before each exit (also before `Return` when `s` is a result variable);
- mark the `Append`s whose slice is `s` (and whose result is assigned to `s`) as allowed to use the frame, and tell the escape analysis
  that their store flows only to `s` up to the `MoveToHeap`, after which `s` holds a heap store.

`MoveToHeap(s)` in the emitter: if `s.ptr` lies in one of the frame arrays of this function's append sites for `s` (compared with the
addresses of those arrays: the emitter knows them), allocate `cap(s)` elements on the heap (or the next size class above `len(s)` when the
elements past the length are never read, as gc), copy, and set `s`. Otherwise nothing.

Correctness rests on exclusivity: while `s` points into the frame, no other variable can, so moving the store is invisible.

## Questions for the review

Is this worth it for goopg? gc's own stack arrays for appends are 32 bytes, as dyigo's, so the saving is the first allocation of a slice
that later grows past 32 bytes and escapes, minus a copy at the exit for slices that do not grow past it. In the CPU profile of
`pgbench -S`, `growslice` is 1 % and the allocator functions about 9 % (all sizes, all callers); goopg's planner builds and returns many
slices per query.

## Tests

To be written with the design after review.

## Review

An agent measured what gc gains and what goopg would. gc's buffer is the same 32 bytes as dyigo's; move2heap lets a slice that escapes grow
through it (`growsliceBuf`) and copies it out once. With go1.27.4, a `[]int` built by n appends and returned takes 1, 2, 3, 3, 4 allocations
for n = 1 to 5 without it (as dyigo) and 1, 1, 1, 1, 1 with it. In goopg under `pgbench -S` the sites of this shape (about 20 per
transaction, out of about 437 allocations) all end with one element: the query has one table, one qualifier and a key of one column. So
the saving is about nothing (at most 0.4 % of the cycles if all grew), and in the case of one element the copy at the exit makes it slightly
worse.

It also found what the draft would have broken: a `MoveToHeap` before `Return` would undo the memory of the caller that dyigo's variants
give to returned slices (design/o2 escape, `Storage::Caller`); the escape analysis is not flow-sensitive, so the pass must run after it and
only change appends left on the heap, as gc does; `range s` keeps a copy and is an exit; named results in functions with `defer` can be
returned after `recover` without passing the move; the check of the frame must be a range, after reslicing; gc's heuristics (one exit, not
in a deeper loop, weight ≥ 2).

A better target from the same profile, taken as item 14: appends of a spread to a slice that does not escape are excluded from the array in
the frame today.
