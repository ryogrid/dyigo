# L6 What a nil check proves, and metadata on loads of runtime data

Status: built in the narrowed form of the review (see "Review"). Item 6 of "L" in TODO.md, from survey/llvm-hint-and-options (A4 and A6). Items 4 and 5 of "L" are option
measurements and are recorded with their results in TODO.md and design/llvm-hints/04-05-options.md.

## A. Dereferenceable after a nil check

**Now.** `check_pointer` (crates/emit/src/lib.rs) emits, before a dereference of `p` of type `*T`:

```
br (p == nil), bad, ok, !make.implicit
```

and then a load or store. After it, LLVM knows `p != nil` on the `ok` path, but not that `p` points to `sizeof(T)` readable bytes.
So it cannot speculate a load of another field of `*p`:
- **out of a branch:** a conditional `p.x` in a loop stays in the loop;
- **across a call.**

**Probe.** A function that loads `p.a` first, and `p.b` under a condition in a loop:
- **Without a hint:** the loop is unrolled with 5 loads of `p.b`.
- **With `call void @llvm.assume(i1 true) ["dereferenceable"(ptr %p, i64 16), "align"(ptr %p, i64 8)]` after the first load:** one
  load, hoisted out of the loop. LLVM 18 reads the operand bundles of assumes for dereferenceability.

**Design.** In `check_pointer`, after `nil_check`, for `p` whose static type is `*T`:
- when `T` is a **struct** (not an array, and not reached through `unsafe` types);
- of size 8 to 512 bytes;

emit the assume with `dereferenceable(sizeof T)` and `align(alignof T)`. A struct value can only be reached through a valid `*T`. A
`*T` made by `unsafe.Pointer` conversion from a smaller object is invalid by the rules of package `unsafe` (rule 1: `T2` no larger
than `T1`).

**Arrays are left out** because the idiom `(*[1 << 30]T)(unsafe.Pointer(p))[:n:n]` breaks that rule in practice, and a speculated
load beyond the real object could fault.

**Not where the nil check is removed** (O5.4 `after_calls`, addresses of variables). Those either are `alloca`s, which LLVM knows,
or would need the same assume at the place of the first check.

**Risks.**
- **Assumes are uses.** They can block some transforms that need one use, and they cost compile time. The size limits and the
  restriction to structs keep their number down; the count is a measure.
- **Pointers that break the rule of `unsafe`.** A struct pointer made from a smaller object (for example a header struct over a
  short byte buffer) would let LLVM read past the object. Such code is invalid Go, but it exists; a fault would show in ck2 or in
  the std tests.

## B. Metadata on loads of runtime data

The type word of an itab (`type_word`, expr.rs) and the method pointers in an itab (`Callee::Method`, stmt.rs) are loaded with
`!invariant.load`. They are never nil after the interface's nil check, so they also get `!nonnull !{}` and `!noundef !{}`.

The code pointer of a func value (`Callee::Value`) is not invariant (a closure on the stack in a loop is rebuilt each time), but it
is never nil once the func value is checked. So it gets `!nonnull !{}` and `!noundef !{}` only.

**Gain.** Small: checks and `select`s on these values fold.

## Measures

1. The number of assumes emitted on goopg, and the build time.
2. tests/diff: a conditional field load in a loop, an interface call in a loop, and a struct pointer made with `unsafe` from a
   smaller object that is only read within bounds. The last checks that the assumption does not fault.
3. ck2, the std ratchet.
4. goopg: `pgbench -S`, TPC-H, text size.

## Review

An agent reviewed the design with probes, including x86 output.

**Soundness.**
- **Speculated reads cannot fault on dyigo's memory.** dyigo never unmaps or protects memory that a pointer can reach:
  - goroutine stacks stay in one read-write mapping, and shrinking only uses `MADV_DONTNEED`;
  - heap memory is never unmapped.

  Only foreign memory (cgo, `syscall.Mmap`) could fault.
- **"Not reached through `unsafe` types" cannot be checked** by the emitter, because the static type is all it sees.
- **`align` can be false for pointer-free headers over bytes.** Misaligned pointers of that kind are tolerated Go on amd64.

**Assumes are not needed.**
- `dereferenceable_or_null(N) align A` on parameters and results, and `!dereferenceable_or_null`/`!align` on loads of pointers, give
  the same hoisting. The dominating nil branch supplies the "not null".
- They cost no instructions and no uses.
- They are sound for nil, which still reaches its panic. Plain `dereferenceable` on parameters would not be.
- The implicit null check still fuses: neither an assume nor an attribute produces machine instructions.

**Part B** is correct:
- the func value is checked before its code word is loaded;
- the itab's type word is loaded only when the itab is not nil;
- every itab slot holds a method.

## As built

- **Part A** applies to `*T` where `T` is a struct with pointers, of 8 to 512 bytes, whose last field has a size:
  - parameters and single results of functions with a Go body get `dereferenceable_or_null(sizeof T) align alignof(T)`;
  - every load of such a pointer gets `!dereferenceable_or_null` and `!align`.

  With pointers in `T`, the collector and checkptr already require a real, aligned object of the type. A trailing zero-size field
  makes Go's size larger than that of C overlays such as `InotifyEvent`. `DYIGO_NO_DEREF` turns Part A off.
- **Part B** as designed: `!nonnull !noundef` on the itab's type word, the itab's method slots and the code word of func values.
- **tests/diff/deref_hint.go:** a conditional field read in a loop, a pointer result, interface and func value calls in a loop, a
  pointer-free header over a short buffer, and a nil argument that must still panic.

## Results

- **ck2.** Passes (only the known `issue32477` under stress).
- **goopg, compared with LoopVersioningLICM alone.**
  - Text: 43 KB smaller.
  - `pgbench -S`: 651.9 → 649.2 k instructions; 1 011 → 1 020 k cycles per transaction, within the noise.
  - TPC-H, in both orders: 1.02, 1.01, 0.99, 1.02, within the A/A spread.
