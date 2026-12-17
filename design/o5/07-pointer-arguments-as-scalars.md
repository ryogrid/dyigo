# O5.7 Pointer arguments as scalars

Status: reviewed; not built (see "Review"). Item 7 of "O5" in TODO.md. Catalogue section 11:
by-pointer argument scalarization, argument promotion.

## Now

- **What LLVM does.** ArgumentPromotion replaces a pointer parameter that the callee only reads by the values it loads, but only for
  functions of internal linkage and with every call site visible.
- **What dyigo does.** Nothing. A call `f(&x)` with a local struct `x` keeps `x` in memory in the caller, so that its address can be
  passed, and the callee loads the fields.

## What would gain

- **The gaining case.** Only calls that pass the address of a local of the caller (`Addr(Var x)`) gain. The caller could then keep
  `x` in registers (SROA), and the callee would take values instead of loading them.
- **Other callers gain nothing.** Callers that pass a pointer they already hold (a field, a heap object, a parameter) would have to
  load the fields themselves, which the callee does now.

## Measured on goopg (after inlining)

Counted were calls of functions whose callers are all known (`tir::callers::known_callers`) that pass `&local` for a pointer
parameter to a struct of at most 64 bytes that the callee neither writes through nor passes on.

| Count | Number |
|---|---|
| Such calls | 74 |
| Functions called | 31 |

## Design (if built)

Clone each such function with the parameter replaced by the struct's fields, and call the clone from the gaining sites only. A
clone keeps every other caller and the method tables unchanged, and avoids the changes of signature that O5.6 avoided.

## Recommendation

Not worth building. 74 call sites in a program of 41 000 functions are noise. Inlining by dyigo (with O5.2's discount) and by LLVM
already covers the small callees where the gain would be largest.

## Review

An agent reviewed this note with probes. Its findings:

- **LLVM does even less than the note said.** ArgumentPromotion did not fire on internal callees either: it takes at most two
  elements, and the nil check comes before the loads without `dereferenceable`.
- **The count was too narrow.** A clone keeps method tables unchanged, so the filter for known callers is not needed, and `&local`
  passed through a temporary (`p := &v; f(p)`) counts too.

  Recounted that way: 491 static calls on goopg. Each saves a few L1 loads.

**Decision.** Not built; the item is replaced by function specialization (TODO O5, item 11).
