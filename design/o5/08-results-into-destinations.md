# O5.8 Results written into their destination

Status: reviewed; not built (see "Review"). Item 8 of "O5" in TODO.md. Catalogue section 2:
return value optimisation, copy elision.

## Now

- **Large results.** Results that do not fit the four return registers go through memory: the caller passes an address
  (`out_params`, `writeonly`).
- **When the destination is a variable.** If the destination is a variable of the caller on the stack, not by reference, not
  captured, and not otherwise used in the call, emit passes the variable's own address, so there is no copy (`call` in
  crates/emit/src/stmt.rs, `direct`).
- **Otherwise.** For any other destination, `g = mk()` with `g` a global, a field or an element, the result goes to a temporary and
  is then copied into the destination, with write barriers if it has pointers.

## Why the other destinations are hard

- **Aliasing.** The callee may read or write the destination while it computes the result: `g = mk()` where `mk` reads `g`.
  Writing the result straight into `g` would show it a partly written value. A proof that the callee does not reach the destination
  is needed, which for globals and heap objects means a mod-ref analysis of the callee.
- **Write barriers.** The callee writes its results with plain stores, as they normally go to the stack. A destination in the heap
  or in a global with pointers needs barriers, so the callee would need a second version that stores with barriers.

## Measured on goopg (after inlining)

Calls whose result goes to a temporary that the next statement stores into memory that is not a variable:

| Count | Number |
|---|---|
| All such calls | 1 971 |
| with a result over 32 bytes | 227 |
| over 32 bytes and without pointers | 36 |

Copies of up to 32 bytes are four moves, about what the extra temporary costs anyway.

## Recommendation

Not worth building. Copies that cost something are 227 sites, of which 36 avoid the barrier problem, and each still needs the
aliasing proof.

## Review

An agent reviewed this note with probes. Its findings:

- **A further hazard: panics.** If the callee panics after writing part of the result, a `recover` could see a half-written global or
  heap object, where Go requires `g = mk()` to leave `g` unchanged. LLVM's own copy elision (MemCpyOpt) refuses for the same
  reason.
- **A safe subcase: `return f(...)`.** The caller's own memory for results is on the stack and `noalias`, so it could be passed
  through. On goopg there are 47 such calls with results over 32 bytes.

**Decision.** Not built: 47 sites. Another item takes its place after items 9 and 10.
