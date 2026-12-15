# O3.7 Range-over-func iterators without allocations

Status: reviewed; built in the form the review proposed (see "Review"). Item 7 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 03, main
finding.

## Now

`for v := range slices.Values(s) { t += v }` in a function that is not inlined makes 4 heap allocations per loop in dyigo (the captured
`t`, the iterator closure, the state, the body closure), none in gc. Cause (survey 03): `devirt::value` (crates/inline/src/devirt.rs) runs
before inlining; when the yield type `func(int) bool` has at most two possible targets in the program, it rewrites the `yield(v)` call in
the iterator into `if code == main.f-range1 { known call } else { indirect call }`. The comparison refers to the body closure
(`ExprKind::Func` inside `CodePtr`), which is an edge in the call graph (`scc::callees`); the body closure has captures, so it has an edge
to its outer function. That makes a cycle `f → slices.Values → Values.func1 → f-range1 → f`, the iterator joins the component of `f`, and
`inline()` gives no cost to components with more than one root, so `slices.Values` is not inlined; the escape analysis then sees an unknown
func value and the closures and `t` escape. With three or more such loops in the program, devirt leaves the call alone, the iterator is
inlined, and everything stays on the stack.

## Idea

In `devirt::value`, do not devirtualise when a target is a closure with captures (`!captures.is_empty()`), the case that gives
`Callee::Known`. Such targets are bodies of range-over-func loops and other closures that capture; for them the devirtualisation before
inlining is what creates the cycle, and it is not needed afterwards: once the iterator is inlined into the function that defines the
closure, the escape analysis resolves the local func value to its one target (`held`/`callees` in crates/escape) and makes the call
`Known`, which the emitter calls directly and LLVM can inline.

Targets without captures (`Callee::Static`) keep the current treatment: they add no edge to an outer function.

## Tests

tests/diff: range-over-func loops over `slices.Values`, `slices.All`, `maps.Keys`, a user iterator returning a closure, with one, two and
three such loops in the program, with `break`, `continue`, `return` and `defer` in the body, panics in the body and in the iterator;
allocations counted with `runtime.ReadMemStats` (none for the first two). IR check: `slices.Values` inlined, no `-range1` closure
allocated. The test suites; instructions of goopg (expected unchanged: 7 such loops, none hot).

## Review

An agent tested the design in a scratch copy. Dropping the devirtualisation removes the allocations (4 to 0), but the `yield` call stays
indirect: in the inlined copy of the iterator, `yield` is a parameter, which the escape analysis does not resolve, and LLVM cannot forward
the code pointer of a closure that is passed to the call itself. Per element on long loops it was about twice as slow as today, where the
guarded `Known` call lets LLVM inline the body. In goopg it would also have lost 1733 devirtualised calls of capturing closures (1277 of
local helpers, 456 callbacks), not 7.

**Built instead (its proposal):** the components the inliner uses (`components_for_inlining` in crates/tir/src/scc.rs) leave out the
functions that only appear as `CodePtr(Func)` operands of the comparisons devirtualisation makes; the escape analysis keeps the full graph.
Only the order of components changes, since such calls are never inlined by the inliner, and the comparison stays correct in every copy.
Measured by the review: no allocations, the loop folds completely, the best time per element of the variants; goopg gets inline costs for
1292 more functions.
