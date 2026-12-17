# O5.5 Interprocedural constant propagation

Status: reviewed; constant arguments built, constant results not (see "Review" and "Result"). Item 5 of "O5" in TODO.md. Catalogue section 11: interprocedural constant argument propagation and return
value propagation.

## Now

- **What LLVM does.** IPSCCP propagates constant arguments and results only for functions of internal linkage, which are about a
  fifth of all (O5.1). Functions called from other modules are `hidden`, and LLVM leaves them alone.
- **What dyigo does.** Nothing at the level of TIR.

## Shared analysis: functions whose callers are all known

`dyigo_tir::callers::known_callers` (crates/tir/src/callers.rs, used by O5.5 and O5.6) marks a function as having only known
callers unless:
- it is a hook of the runtime (`p.hooks`), called by symbol (`p.called`), or the program's start;
- it is in a method table (`IfaceMethod::func` or `direct`);
- it is a func value in static data (`Data::Func`) or in code (`Func`, `Closure`), or the target of `Callee::Known` or of
  `Forward`;
- it is external, has assembly (`abi0`, `abi0_entry`), or a C frame.

This is the exclusion list of the O5.4 review.

## Measured on goopg (after inlining)

| Count | Number |
|---|---|
| Functions | 40 949 |
| with only known callers | 22 368 |
| with a parameter that receives the same literal at every call | 311 (360 parameters) |
| Results that are the same literal on every return | 822 (338 of them an `error` that is always nil) |
| Static calls of those functions | 511 |

Most such results belong to methods, which are called through interfaces.

## Design

Both parts work in emit, without changing TIR or the ABI. The function keeps its parameters and results, so declarations, itabs and
thunks stay the same.

**Constant arguments.**
- Applies to a parameter `p` of a function with only known callers if every static call passes the same literal: `Zero`, `Bool`,
  `Int`, `Float` or `Str` of the same type (`callers::constant_args`).
- It must not be reassigned, by reference or captured by reference.
- At the start of the function, emit declares `p` with the literal instead of the incoming value. LLVM then folds it within the
  function.
- Closures that capture `p` by value read the variable, which holds the same value.

**Constant results.**
- Applies to a result variable of a function that every `Assign` and `Declare` sets to the same literal (`Zero`, `Bool` or `Int`),
  and that no call or other statement writes through a destination.
- After a static call of that function, emit sets the destination variable to the literal instead of the returned value.
- The function itself is unchanged, so calls through interfaces stay correct.
- A function with `recover` is excluded: a recovered panic returns the result variables as they are, which may differ.

**What it buys.** Folding in the callee (branches on a constant flag) and in the caller (`if err != nil` after a call of a function
that never fails becomes dead code). The counts above say this is rare; the gain is expected to be small and the cost is low.

## Measures

The counts of changes, goopg's `pgbench -S` and TPC-H, text size, tests/diff with a constant flag and a function whose error is
always nil (called directly and through an interface), and ck2.

## Review

An agent reviewed this note and 06 together. Its findings:

1. **`known_callers` looks complete.**
   - `go` and `defer` thunks are TIR closures.
   - Calls through linknamed declarations resolve to the definition.
   - Exports to C are in `p.called`, callbacks of the runtime in `p.hooks`.
   - `FuncPCABI0` wraps a `Func`.
   - Finalizers and method values are func values.
   - Generics are stenciled.

   `Forward` of a `Known` callee should be marked explicitly.
2. **The rule for constant results is unsound.** emit zeroes result variables at entry, so `func f(c bool) (r int) { if c { r = 7 };
   return }` would count as always 7. It also needs exclusions for frames with `defer`, captured results and partial writes. After
   the fixes, few of the 511 calls would remain. Not built.
3. **Constant arguments need the literal's type to equal the parameter's.** A linkname caller may pass `uintptr` for a pointer.
4. **06:** agreed not to change signatures. Instead, callers pass zero for parameters the callee never reads, so that LLVM can drop
   the computation of the argument; zero, not `poison`, because the collector scans pointers.

## Result

Built in emit (`Emit::interprocedural`):
- **Constant arguments:** a parameter is declared with the literal that every caller passes.
- **Zero for unread parameters:** callers pass zero for parameters that the callee never reads (design/o5/06).

**Found while testing.** Variants of functions (`Storage::Caller`) use their first parameter without any `Var` in TIR. Missing that
made many programs crash, so functions with such storage keep their first parameter as read.

tests/diff/ipo.go: a constant flag, and unread parameters whose arguments have side effects or panic; it matches gc at -O0 and -O2.

goopg:

| Measure | Result |
|---|---|
| Parameters with a constant from all callers | 291 |
| Parameters never read, given zero | 1 105 |
| Text | 18 KB smaller |
| `pgbench -S` and TPC-H | the same |
| ck2 | passes |
