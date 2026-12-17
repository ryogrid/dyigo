# L1 Attributes of the allocators for LLVM

Status: built, after review. Item 1 of "L" in TODO.md, from survey/llvm-hint-and-options (A1 with the part of A4 for new objects).

## Now

Every heap object that crates/emit allocates goes through `allocate` in crates/emit/src/barrier.rs:
- **The call.** It calls `runtime.newobject` (sizes over 80 bytes), `runtime.mallocgcTinySC2` (sizes under 16 bytes without
  pointers), or `runtime.mallocgcSmall{NoScan,ScanNoHeader}SC<n>`.
- **The variants always get `needzero = 1`.** The tiny allocator hands out pieces of a block that was zeroed when it was allocated.
  So every object comes back zeroed.
- **Call-site attributes.** In packages other than the runtime's (`attributed`), the call carries `noalias nonnull` on the result
  (`fresh_result`) and `memory(read, inaccessiblemem: readwrite)` (`Effects::Hidden`).

**What LLVM cannot do with these** (probe in the survey, rerun with the current attributes):
1. Delete an allocation whose result is used only by stores.
2. Fold a load from a new object, before any store to it, to zero.
3. Hoist a conditional load from a new object out of a loop. It does not know that the pointer can be dereferenced.

## Design

In `allocate`, when `attributed`, the call also gets:
- **`allockind("alloc,zeroed")`** as a call-site function attribute. LLVM's `getAllocFnKind` reads the call site's attributes
  first, so the declarations need not change. This gives (1) and (2). `"alloc-family"` is not needed (survey review).
- **`dereferenceable(size)` and `align A`** on the result, where `size` is the size requested. `A` follows the runtime's rules:
  - the tiny allocator aligns to 8, 4 or 2 by the low bits of the size;
  - size classes are multiples of 8;
  - so `A = min(8, size & -size)` for the tiny allocator and 8 otherwise (see "Review").

  This gives (3).

**Not for `makeslice`, `makeslicecopy` or `growslice`.** They panic on bad sizes, and with `allockind` LLVM may delete such a call
whose result is unused, along with its panic (survey review). They keep what they have.

**Not in the runtime's own packages,** as for the other call-site attributes: a collection that an allocation starts writes globals
of those packages.

## Measures

1. tests/diff: a new object whose fields are read before any store, one that is never used, and a loop with a conditional field
   load. The output must be the same as gc's.
2. ck2 and the std ratchet. Tests that count allocations could see fewer; none is known to depend on an unused allocation.
3. goopg: `pgbench -S` instructions and cycles, TPC-H; the text size.

## Review

An agent reviewed the design, with probes through dyigo's pipeline. It confirmed:
- **Zeroing.** The tiny block is cleared before any piece is handed out, and the other variants and `newobject` zero with
  `needzero`.
- **The three effects** (delete, fold to zero, hoist) work with the attribute at the call site, under statepoints and dyigo's late
  passes.
- **Deletion is sound.** Finalizers, weak pointers and KeepAlive capture the pointer, and the exact-count allocation tests count
  allocations that do not go through `allocate`.

It suggested:
- **`dereferenceable` and `align` in the runtime's packages too.** They say nothing about side effects. Done.
- **Alignment 16 for sizes above 80.** This was wrong, and it broke std tests:
  - Objects with pointers above 512 bytes start after an 8-byte malloc header, so they are only 8-aligned.
  - LLVM used `vmovaps` to clear part of `new(scanner.Scanner)` and faulted.
  - The alignment is now 8 for everything that is not tiny, and tests/diff/allockind.go has such an object.

## Results

- **ck2.** Passes (only the known `issue32477` under stress). tests/diff/allockind.go gives the same output as gc.
- **goopg.**
  - Text: 6.6 KB smaller.
  - `pgbench -S`: 653.1 → 651.3 k instructions, 1 020 → 1 022 k cycles per transaction.
  - TPC-H geometric means: 0.99 and 1.02.

  All within the noise.
