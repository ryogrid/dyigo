# O3.14 Appends of a spread may use the array in the frame

Status: reviewed (see "Review" at the end), built. Item 14 of "O3 What gc does and dyigo did not" in TODO.md, found by the review of item 12.

## Now

`Emit::append` (crates/emit/src/stmt.rs) takes the first array of a slice from the frame (`MAX_FIRST` = 32 bytes, once per site, when
the slice is empty) if the escape analysis gives the append `Storage::Stack` or `Caller`, but only for appends of single values
(`spread.is_none()`, and `room >= elems.len()`). `append(s, xs...)` onto an empty slice always calls `growslice`. In goopg under
`pgbench -S`, the review of item 12 found such sites at about 6.4 allocations per transaction (`costindex.go:674`, 4.1 per transaction,
16 bytes; `pathbitmap.go:96`; `joinsearchseam.go:1296`), of slices that do not escape.

## Idea

Allow the spread: the same path, with the test of room made at run time: `len(s) == 0 && unused && len(xs) <= room`. The elements
are copied into the array as now after `growslice` (`typed_copy` for elements with pointers, `memmove` otherwise).

For elements with pointers, `typed_copy` calls `runtime.typedslicecopy`, which runs the bulk write barrier on the destination; for a
destination in the frame it must not (or it must be harmless): the runtime's `bulkBarrierPreWrite` returns early for addresses that are not
in the heap (`inheap`/`spanOf`), which holds for dyigo's stacks as well (they are not spans of the heap, see crates/rt/src/stack.rs).
To be checked; otherwise use a plain copy for destinations in the frame (the frame is scanned conservatively, so no barrier is needed).

gc does not do this (walk rewrites spread appends and gives them no buffer); dyigo's frame arrays for appends are its own already.

## Tests

tests/diff: `append([]T(nil), xs...)` and `append(s[:0], xs...)` with `xs` of length 0, 1, room, room+1, of ints, strings and pointers,
in loops (the array is used once per call), results that do not escape and that are modified after; under `DYIGO_GCSTRESS=1` and
`gccheckmark` with pointer elements. Allocations of goopg per transaction.

## Review

An agent reviewed the design and found it right; the three sites in goopg get `append Stack` from the escape analysis already, and their
sources fit (one column, one path, one conjunct). Taken in: the test at run time must include `len(xs) <= room` (the single appends rely on
a test at compile time); `room > 0` at compile time, since a spread has no elements to count; not in functions that call `runtime.GC` when
the elements hold pointers, as the frame arrays are not cleared when they die there. The barrier question is settled: stacks are one
anonymous mapping outside the heap, so `bulkBarrierPreWrite` returns early, and `Stmt::Copy` already calls `typedslicecopy` on frame
arrays. Also taken: the memory of the caller (design/o2 variants) for spreads, by giving them a size in `variant.rs`, which covers clones
such as `append(s[:0:0], s...)`.
