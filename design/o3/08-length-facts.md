# O3.8 Facts about lengths for LLVM

Status: reviewed (see "Review" at the end), being built. Item 8 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 02 #1–4.

## Now

gc's prove pass knows that lengths and capacities are in [0, MaxInt] (bounded further by the element size), that `len ≤ cap`, and that
the arithmetic of slicing and of `append` does not overflow. dyigo tells LLVM none of it:

- slices and strings are loaded from memory as one aggregate (`Emit::load`); LLVM's SROA splits it into scalar loads without any `!range`;
- `slice()` (crates/emit/src/expr.rs) computes `hi - lo`, `max - lo` and `lo * size` with plain `sub`/`mul` after the checks;
- `append` (crates/emit/src/stmt.rs) computes `len + extra`, `len * size` and the address of the first new element with plain `add`, `mul`
  and `getelementptr` without `inbounds`.

So `i >= 0 && i < len(s)` stays two compares, `len(s)+1 > len(s)` is not folded, `len/c` stays a signed division, and SCEV cannot prove that
`len*size` does not wrap.

## Idea

Facts that hold for every Go value, written where they are produced:

1. **Loads of slices and strings** (`Emit::load` for types whose LLVM type is `{ptr, i64}` or `{ptr, i64, i64}`, i.e. slices and strings
   themselves, not structs containing them): load the words separately and build the aggregate, with `!range !{i64 0, i64
   -9223372036854775808}` (the range [0, 2^63)) on the length and capacity. The metadata cannot be put on an aggregate load, and no pass
   adds it when splitting one, so the emitter writes the scalar loads itself. Loads from the frame are removed by SROA with their metadata;
   the facts stay on values loaded from the heap, globals and boxes. Slices inside loaded structs get nothing.
2. **`slice()`**: `sub nsw` for the new length and capacity (both operands in [0, 2^63)); `nuw` as well on the length (`lo ≤ hi` is
   checked) and on the capacity only when `hi` or `max` was given and so checked against the capacity (with `s[lo:]` it rests on `len ≤
   cap`, which only a torn read under a data race breaks); `mul nuw` for `lo * size` (not `nsw`: `unsafe.Slice` allows `cap * size` up to
   the end of the address space).
3. **`append`** and **`extend_slice`**: `add nuw` for `len + extra` (both < 2^63, so the sum does not wrap as unsigned; it can exceed
   MaxInt, which `growslice` reports); after the growth check: `mul nuw` for `len * size` and `getelementptr inbounds` for the element
   address (inside the array, or at its end when nothing is added; with a nil base the offset is 0).

Not: a bound smaller than 2^63 from the element size (`unsafe.Slice` and `unsafe.String` allow lengths up to the address space divided
by the size, and arrays of zero-size elements any length); `len ≤ cap` (a relation, which metadata cannot express; `llvm.assume` was tried
for lengths, TODO.md M4: compile time up 1 %, nothing gained in loops); parameters (LLVM 18 has no `range` attribute on parameters).

## Correctness

Each fact must hold for every value the program can produce, or LLVM may turn its violation into poison:

- lengths and capacities of slices and strings are ≥ 0 and ≤ MaxInt: Go's checks (`makeslice`, `growslice`, `unsafe.Slice`, conversions,
  slicing) make every one so, and the runtime and reflect produce no others. Memory read by a data race can hold a torn slice, but each word
  is one written by the program.
- `lo * size ≤ cap * size`, the size of the backing object, which is < 2^63.
- the element address of `append` is within or at the end of the array after growth.

## Tests

The test suites (the std library tests exercise slicing and strings heavily); IR checks that the facts are there; small functions whose
code gets shorter (`i >= 0 && i < len(s)`, `len(s)/8`, `len(s)+1 > len(s)`); instructions of goopg in `pgbench -S` and TPC-H; compile time.

## Review

An agent reviewed the design and checked the facts against unsafe.Slice and unsafe.String, reflect, the runtime's own slice headers,
cgo, zero-size elements and goopg's sources: all hold. Taken in: `nsw` on products is wrong for `unsafe.Slice`; `nuw` on the capacity of
`s[lo:]` rests on `len ≤ cap`; SROA does not carry metadata, the scalar loads are written by the emitter; `extend_slice` gets the same
flags. A violated `!range` gives poison, which becomes undefined behaviour at the bounds check, as gc's prove pass relies on the same facts.
Expected payoff: low (under 0.5 % on TPC-H), compile time unchanged.
