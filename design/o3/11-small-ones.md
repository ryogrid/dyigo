# O3.11 Small ones

Status: reviewed (see "Review" at the end), 1 to 3 being built, 4 dropped. Item 11 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey README
items 13 and 14.

The survey lists small gaps, each of low cost and low benefit. Taken here, those that are cheap, local and safe:

1. **`bits.RotateLeft*` with a variable count** (01 #57b): dyigo compiles the Go body (`x<<k | x>>(n-k)` with Go's shift semantics),
   whose `select` for counts ≥ the width keeps LLVM from recognising a rotation. As an intrinsic: `llvm.fshl.iN(x, x, k & (N-1))`, which is
   `rol`. The count, a Go `int`, is truncated to N bits; `fshl` takes it modulo N, so a negative count rotates right, as Go's
   `uint(k) & (N-1)`. goopg and its dependencies do not use it; general programs with hashes do.
2. **`make([]T, 0)` and `make([]T, 0, 0)` with constant zero** (01 #17): calls `makeslice`; the result is `{&zerobase, 0, 0}` without a call,
   as gc does for the escaping case (gc uses a `[0]T` on the stack otherwise); also on dyigo's stack path, which called `makeslice` for a
   capacity of 0.
3. **`len([]rune(s))`** (02 #22): builds the slice; gc counts the runes (`countrunes`). Lowered to `runtime.countrunes(s)`, which counts an
   invalid byte as one rune, as the conversion does.
4. **`willreturn`** on the calls of `convT*`, `convTstring`, `convTslice`, `convT16/32/64`, which allocate and return (02 notes): an unused
   conversion can then be removed by LLVM.

Not taken: inlining functions with `select` (needs the inliner to copy select cases with their temporaries; rare in hot code); unused
global maps built at start-up (start-up only); pruning methods kept for interfaces (binary size); `[]byte(a+b)` with one copy (rare);
`align`/`dereferenceable` on allocation results and `nonnull` on `mapassign` (no known effect).

## Tests

tests/diff: `bits.RotateLeft{8,16,32,64}` and `RotateLeft` with counts from -130 to 130, constant and variable; `make([]T, 0)` and
`make([]T, 0, 0)` compared with nil, appended to, of zero-size elements, `cap` 0; `len([]rune(s))` for ASCII, multi-byte, invalid UTF-8 and
empty strings; unused conversions to interfaces. IR checks: `fshl`, no `makeslice`, no `stringtoslicerune` for the length. The test suites;
instructions of goopg.

## Review

An agent reviewed the design. Item 4 is dropped: `willreturn` does not let LLVM delete a call that writes memory
(`inaccessiblemem: readwrite`); that would need `allockind`, which must not be put on `convT*` since they return shared static pointers
for small values. Taken in: gc gives `zerobase` only to escaping `make([]T, 0)`; the check goes before the stack path; `countrunes` rather
than `unicode/utf8`, which may not be loaded; the count of a rotation is truncated. Payoff for goopg under `pgbench -S` and TPC-H: none
for any of the four (no rotations with variable counts, `make([]T, 0)` per query at most, `len([]rune(s))` only in `char_length` and
`length`). Items 1 to 3 are built because each is a few lines and matches gc.
