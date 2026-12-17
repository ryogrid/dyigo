# O5.4 Non-nil parameters across calls

Status: reviewed; the review replaced the design (see "Design after the review" at the end), which is built. Item 4 of "O5" in TODO.md. Catalogue sections 6 and 10: redundant nil-check elimination, non-null
propagation, applied across calls.

## Now

**Within a function.** emit skips the nil check of a dereference when the pointer is known not to be nil (`Emit::not_nil`):
- `Addr`, `New`, `Func`, `Closure`;
- a variable declared once from such a value, neither reassigned nor by reference (`FuncState::not_nil`).

LLVM folds checks that an earlier check dominates. ImplicitNullChecks turns many of the remaining ones into faulting loads, recorded
in `go_faultmaps`.

**Across calls nothing is known.** A parameter is checked at each dereference unless LLVM sees the same check earlier. When a
function is inlined, the caller's knowledge flows in; when it is not, the callee checks again what every caller has made sure of.

**Measured on goopg (static).** Of the dereferences emit checks:

| Pointer | Checks |
|---|---|
| a parameter | about 60 000 |
| another variable | 128 000 |
| another expression | 19 000 |

The binary still has 51 700 calls of `rt_panic_nil`: explicit checks that ImplicitNullChecks did not turn into faulting loads. Each
is a compare and a predictable branch: cheap, but code, and a branch that keeps some loads from being hoisted.

## Design

**A whole-program analysis on TIR** (crates/emit, before emission), to a fixpoint. A pointer parameter `p` of `f` is non-nil when:
1. **All callers of `f` are known.**
   - Every reference to `f` is the callee of a `Stmt::Call` with `Callee::Static(f)` or `Callee::Known(f, _)`, or `wrapper_of`.
   - There is no `Func(f)` or `Closure(f)` value elsewhere.
   - `f` is not in a method table (`p.methods`), not external, not exported to C (`//export`), not `main` or `init`.
   - `f` is not called through `Forward`, `go` or `defer` with a value.
2. **Every call passes, for `p`, a non-nil expression:**
   - `Addr`, `New`, `Func`, `Closure`, or a conversion of one;
   - a variable of the caller that `FuncState::not_nil` would accept, computed the same way on TIR;
   - a parameter of the caller that is itself non-nil (the fixpoint);
   - a variable assigned once from the result of a call of a function whose results are non-nil (below).
3. **`p` is not reassigned, not by reference, not captured by reference.**

**Results.** A result of pointer type of `f` is non-nil when every assignment to it (`Assign` to the result variable, `Declare` of it)
is a non-nil expression by the same rules. Then the variables that take that result in callers, `Stmt::Call` destinations assigned
once, count as non-nil.

**Iteration.** Start from "all non-nil" for the candidates and remove what fails, until nothing changes: a greatest fixpoint, which
is right for recursion.

**Use.**
- The parameters found go into `FuncState::not_nil` at the start of the function, so their dereferences have no check.
- Their LLVM parameters get `nonnull`, on the definition and on the declarations in other modules.
- Results get `nonnull` the same way. This is safe because nothing about memory is claimed: a `nonnull` that is wrong would be
  undefined behaviour, but the analysis only claims it when every path assigns a non-nil value.

**Methods.** Methods are excluded by rule 1 as soon as an interface may call them through an itab. Methods called only statically,
which is the common case for pointer receivers inside a package, qualify.

**Inlined copies.** Bodies inlined by dyigo's inliner are copies; the analysis runs after inlining, on the final bodies.

## Measures

1. **A count:** parameters and results found non-nil, and nil checks removed, on goopg (static), and the change in calls of
   `rt_panic_nil` and in text size.
2. **goopg:** `pgbench -S` and TPC-H.
3. **Tests:**
   - tests/diff: a method called with a nil receiver through a function value (not covered: the check stays), a function called
     only with `&x`, recursion, a nil passed through two levels (stays checked);
   - ck2.

## Risks

- **Missed callers.** Every way to obtain a function value must exclude it: `reflect` (method values), `go:linkname` from assembly,
  the itabs, method expressions, `Forward`. A missed one makes a nil dereference a fault in a function without a check. That is
  still a fault, handled as a nil dereference panic if the pointer is used at an offset under 4096, so it is not memory unsafety.
  But a wrong `nonnull` would let LLVM drop other checks, so the parameter attribute is the risk to guard.
- **Effect.** Mostly code size and branches, probably under 1 % of instructions.

## Review

An agent reviewed this design with probes. Its findings:

1. **Rule 1 missed callers.**
   - func values in static data (`Data::Func`);
   - both entries of method tables (`func` and `direct`);
   - functions called by symbol (`p.hooks`, `p.called`, `abi0_entry`).

   Also, `Callee::Known` always comes with a func value, so it must exclude the function, not count as a known call.
2. **LLVM `nonnull` must not be used.** On a parameter it lets LLVM fold `if p == nil` to false, so a missed caller changes control
   flow, not only which trap fires. The rule for results was unsound: emit zeroes named results itself, so
   `func f(c bool) (p *T) { if c { p = &T{} }; return }` would have been marked non-nil.
3. **Few checks would go.** One caller passing a field, an element or interface data kills the parameter. LLVM already removes
   dominated checks, and ImplicitNullChecks makes many first checks nearly free. Estimated: well under 1 % of instructions.
4. **Panics.** A wrongly removed check in front of an access at an offset of 4096 or more turns a recoverable nil panic into a fatal
   fault, or worse.
5. **Recommendation.**
   - Build the set of functions whose callers are all known once, for O5.5 and O5.6, and add "non-nil" to O5.5's lattice there,
     without LLVM attributes.
   - For O5.4, build the reverse rule instead, which needs no knowledge of callers.

## Design after the review

**The reverse rule.** If a callee dereferences a parameter on every path before it can return, then after the call returns the
argument is not nil: had it been nil, the callee would have panicked, and a panic never resumes after the call, recover or not. This
holds for every function, including methods behind itabs and exported ones. LLVM cannot use it, because it does not see that the
callee checks.

**Summaries.** A parameter `p` of `f`, not reassigned, is *checked on entry* if one of `f`'s top-level statements dereferences it
before the first statement that may branch or return:
- a statement may branch or return if it is `If`, `Loop`, `Block`, `Inlined`, `Label`, `Goto`, `Break`, `Continue`, `Return`,
  `Select`, `Defer`, `Go` or `Recover`;
- an expression dereferences `p` if it has `Deref(Var p)` outside the right operand of `&&` or `||`;
- a statement also dereferences `p` if it calls a function statically with `p` as an argument whose parameter is checked on entry.

Summaries are computed bottom-up over the components of the call graph. Within a component, a call does not count.

**Use in emit.**
- After a static call (`Callee::Static`) whose callee checks parameter `i` on entry, an argument that is a variable `v`, neither
  reassigned nor by reference, counts as non-nil (`FuncState::after_calls`).
- This only holds for the statements after it in the same list: the set is restored at the end of the list, and emptied at a
  `Label`, which a jump may reach without passing the call.
- No LLVM attribute is used. A wrong summary would drop an explicit check in the caller; the dereference in the callee that it relies
  on comes first anyway.

**Measures.** The number of checks removed (static) on goopg, the calls of `rt_panic_nil` left in the binary, and `pgbench -S` and
TPC-H; tests/diff with a nil argument passed to a function that does not check it, one that checks it after a branch, and goto
over the call.

## Result

- tests/diff/nonnil_after.go: a nil argument to a function that checks after a branch, a goto over the call, a call in one branch
  only; it matches gc at -O0 and -O2. In it, one check is removed, the one after `first(t)`.

goopg:

| Measure | Result |
|---|---|
| Calls of `rt_panic_nil` in the binary | 51 748 → 51 533 (215 fewer) |
| Text | 14 KB smaller |
| `pgbench -S` and TPC-H | the same |
| ck2 | passes |

The gain is small, as the review expected. The analysis of functions whose callers are all known, which the original design needed,
is left to O5.5 and O5.6, where it pays for itself.
