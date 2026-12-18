# L7 Slice headers read through pointers, out of loops

Status: built after review; see "Review" and "As built". Item 7 of "L" in TODO.md. It follows from the FFT benchmark (bench/fft), whose butterfly loops LLVM does
not vectorize in dyigo's output.

## Problem

```go
func (p *Plan) step(re, im []float64, half, step int) {
    ...
    for k := range ar {
        wr, wi := p.wre[k*step], p.wim[k*step] // slice headers in *p
        ...
        br[k], bi[k] = ...                     // stores of float64
    }
}
```

**What LLVM sees.** LLVM has no type-based alias information for Go. A store of a `float64` to `br[k]` might, for all it knows, change
the `Plan` struct, so it reloads the headers of `p.wre` and `p.wim` (pointer and length) in every iteration.

**What that costs.** The loop is not vectorized, and every iteration has the extra loads and their bounds checks.

**Probe.** The same loop in variants, compiled by dyigo with `-march=v3`:

| Variant | `ymm` instructions |
|---|---|
| As above | 0 |
| The headers copied to locals before the loop, stride kept | 144 |
| Unit stride, but through `p` | 0 |

So the obstacle is the reload, not the stride and not the bounds checks.

**How common it is.** The pattern is common Go: a method with a pointer receiver that loops over a slice field (`for i := range
s.buf { s.buf[i] ... }`). In that form the stores themselves go to the slice in the struct, and the same reload happens.

LoopVersioningLICM (enabled in L5) is meant for this, but does not fire here.

## Design

A pass over TIR, `crates/inline/src/hoist.rs`, run just before `split_loops` (bounds.rs), after escape analysis. It finds loops for
which it can make a second version.

**Candidates.** A loop qualifies when:
- it is innermost and small, with the same filter as `split_loops`: no calls, no allocations, at most `MAX_NODES` nodes;
- it contains header expressions `p.f`, that is `Field(Deref(Var p), f)` of slice type, where `p` is a local pointer variable
  (not address-taken, not changed by closures) that the loop does not assign;
- **its stores** go only to:
  - local variables (not address-taken), or parts of them;
  - elements of slices, `s[i] = v`, where `s` is a local slice variable that the loop does not assign, or one of the header
    expressions `p.f`.

  No other store through a pointer is allowed: a store to a field of any struct reached by a pointer, and any store through
  `Deref`, disqualify the loop.

**The transformation.**

```
if p != nil && no-overlap(...) { h := p.f; <loop with h for p.f> } else { <loop as it was> }
```

**The condition.** `p != nil` for every `p`, and, for every written slice `w` and every `p`, that the bytes
`[w.ptr, w.ptr + len(w)·size(elem))` and `[p, p + size(*p))` do not overlap.
- It is computed with `DataPtr`, conversions to `uintptr` and integer comparisons.
- `&&` short-circuits, so `p.f` (when `w` is a header) is read only after `p != nil`.
- Stores to `w` are bounds-checked, so indices stay within `len(w)`.

**Why it is sound.** In the fast version:
- the loop writes only to locals and to the elements of the slices in `W`;
- none of these elements lies in any `*p`;
- nothing else runs (no calls).

So `p.f` cannot change during the loop, except by another goroutine without synchronization. That would be a data race, and Go's
memory model lets a racy read observe the earlier value, as for any load that LLVM hoists.

**The nil check moves.** When the loop would have run zero times, `p.f` is never read, and the condition's `p != nil` sends a nil
`p` to the original loop, which keeps its behaviour, including the panic at its first iteration.

**Afterwards.** `split_loops` then sees `h` as a local slice and can also remove the bounds checks of `h[k]` with its own version.
LLVM vectorizes the fast loop with its own run-time checks between the arrays.

**Limits.** At most 4 header expressions and 4 written slices per loop. The condition is linear in their product, at most 16
comparisons.

## Measures

1. A count of loops versioned in goopg and the standard library.
2. tests/diff/hoist_headers.go:
   - the FFT-like loop;
   - `s.buf[i] = ...` in a method;
   - a slice that does overlap the struct (made with `unsafe`), which must take the slow loop and give the same results;
   - a nil receiver with a zero-length loop, and with a non-empty one (panic);
   - a loop that assigns `p.f` (not a candidate).
3. bench/fft before and after; `ymm` in `TransformSplit`.
4. ck2; goopg `pgbench -S`, TPC-H, text size.

## Review

An agent reviewed the design with probes. It found the argument sound, and pointed out:
- **Which variables count as changed by a store.** This must not reuse bounds.rs's `root()`, which looks through slice indexing (a
  store to `s[i]` would mark `s` as changed). The part-of-a-local rule follows only fields and array elements. `w[i].f = x` is
  allowed; `w[i].s[j] = x` disqualifies the loop.
- **Compare against the fields that are read, not all of `*p`.** Each written slice is compared with the bytes from the first to
  the last field read. This is equally sound, and a slice of another part of `*p` (for example an array field) does not force the
  slow loop.
- **Four copies of a loop.** `split_loops` would version both branches again. The original loop, now the slow branch, is marked so
  that `split_loops` leaves it alone.
- **Scalar fields and globals have the same problem**, for example `i < s.n` as a limit and a global table `table[i]`. They are
  read once too, under the same condition; a global needs no nil check.

## As built

**crates/inline/src/hoist.rs**, called at the start of `split_loops`. `DYIGO_NO_HOIST` turns it off, and `DYIGO_HOIST_STATS` prints
the number of loops versioned.

**What is read once.**
- Fields `p.f` of slice, pointer or scalar type through a local pointer variable that the loop does not change, and globals of
  those types.
- At most 6 of them, and at most 6 slices written.

**Copies.** Variables declared in the loop as copies of a slice that does not change, or of a value read once, count as that
slice. Range loops make such copies, and so do assignments like `p.s[i] *= k`.

**What the probes found.**
1. **The FFT's butterfly loops.** They were versioned, but LLVM still did not vectorize them: the bounds checks of `p.wre[k*step]`
   leave extra exits ("could not determine number of loop iterations").
   - Extending bounds.rs to indices `i*f` let LLVM vectorize `TransformSplit` (20 `ymm` instructions). It made the FFT 0 to 34 %
     slower.
   - Most of the FFT's inner loops run 1 to 64 times, so the run-time checks at each entry and the strided gathers cost more than
     the vectors gain. The extension was dropped.
   - With the hoisting alone, the FFT is unchanged (within ±2 %).
2. **Methods that loop over a slice field.** These are the common case: `for i := range v.buf { v.buf[i] *= v.k }` and
   `v.buf[i] += v.k * x[i]`, each in a method that is not inlined. Before, they were not vectorized, because the header was reloaded
   after every store. Now they are.

   In a micro-benchmark (4096 elements, scale and axpy as methods, plus a sum):

   | | gc (v3) | dyigo before | dyigo after |
   |---|---|---|---|
   | time per round | 7.2 µs | 7.6 µs | 3.7 µs |

   The sum of floats is not vectorized: that would need reassociation, which Go does not allow.

**Tests.** tests/diff/hoist_headers.go covers:
- the FFT-like loop;
- `s.b[i] *= s.k` in a method, and a limit in a field;
- a slice that overlaps the struct through `unsafe` (the slow loop runs, with the same results);
- a written slice that overlaps another field than the one read;
- a nil pointer with no rounds (no panic) and with rounds (a panic);
- a loop that assigns the field, and stores to a slice inside an element (`rows[i].cells[0]`);
- a global table.

Its output is the same as gc's, optimized and at -O0.

**A fault found by ck2.** The first version also read once the globals and fields of loops that only watch them. It hung
tests/diff/busywait.go:
- `for !done {}` waits for another goroutine;
- `readCounter` breaks out of a counted loop when a global changes.

gc reads these again in each round, and dyigo keeps that on purpose (R4, design/o4/07). Two conditions now leave such loops alone:
- loops without a post statement, the form that gets R4's barrier;
- loops that neither read nor write a slice.

## Results

- **ck2.** Passes, except the known `issue32477` under stress. tests/diff/busywait.go and hoist_headers.go give the same output as
  gc.
- **goopg.** It has few numeric loops over slice fields:
  - 320 loops versioned in the whole program, including the standard library;
  - text +83 KB (+0.2 %);
  - `pgbench -S`: 653.2 → 653.9 k instructions and 1 026 → 1 032 k cycles per transaction;
  - TPC-H geometric means: 1.00 and 1.00, and in reverse order 1.00 and 0.98.

  Neutral.
- **bench/fft.** Unchanged, within ±2 %.
- **Micro-benchmark of methods over slice fields.** 7.6 → 3.7 µs per round, twice as fast; gc takes 7.2 µs.
