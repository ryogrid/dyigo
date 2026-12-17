# O5.3 Closures called through a variable, inlined before escape analysis

Status: reviewed; a narrow version is built (see "Narrow version" at the end). Item 3 of "O5" in TODO.md. Catalogue section 1: closure simplification (converting calls of closures to
direct calls and inlining them). This builds on design/o3/06-closure-inlining.md, which an agent reviewed and which was postponed;
this note answers the gaps that review found, and asks again whether the item is worth building.

## Now

- **What happens to such calls.** A call `f(x)` where `f` is a local variable holding a closure is `Callee::Value(Var f)` in TIR.
  - The escape analysis resolves variables with one target and makes such calls `Callee::Known(g, ..)`; emit makes them direct
    calls.
  - LLVM then inlines `g` when small, and SROA forwards the stores into the stack closure object.
- **What is lost.** Only what is decided before LLVM:
  - an object that `g` allocates and returns or stores into a capture is decided by escape analysis as for an unknown callee's
    result: it goes to the heap;
  - parameters of `g` that are pointers to the caller's objects are summarised as for any call, which is already precise for
    `Known` calls (`escape` uses the summary of `g`).
- **What the earlier review measured.** goopg has 626 such call sites, none on the paths of `pgbench -S` or of TPC-H per row.

## Design (o3/06, with the gaps closed)

**The candidate call.** `Stmt::Call { callee: Callee::Value(Var v) | Callee::Known(_, Var v), .. }` in function `c` is expanded like
a static call of `g` when:
- `v` is a local of `c` (owner `c`), neither reassigned nor address-taken, with exactly one `Declare(v, e)` in `c`. Here `e` is
  `Closure(g)`, `Func(g)`, or `Var w` of such a variable;
- `g.outer == Some(c)`, so that the captures of `g` are variables that `c` names;
- `g` has no `defer`, `recover` or `go`, and does not refer to itself;
- `g`'s cost (below) is within `MAX_COST`, or within `2 * MAX_COST` if `v` has exactly one call.

**The gaps of the review, closed:**
1. **Closures have no cost.**
   - Costs are computed for every closure of a component, not only for its root. A closure's cost is that of its body, with the
     discount of O5.2.
   - In `Cost::stmt`, an `Inlined` closure counts its real cost, not 2, so its outer function does not look cheap.
2. **Order within a component.** Closures are processed before their outer function: the component's functions are sorted so that
   inner closures come first. A closure's own calls are inlined before it is copied into its outer function.
3. **Calls that an expansion exposes** (a closure returned by an inlined call, the `yield` inside an expanded iterator) are found by
   running `stmts` once more over the bodies of `Inlined` statements that came from this round, at most twice. The 4 rounds of
   devirtualisation already bound the work.
4. **Variables declared more than once** (loop variables copied in `post`, `Declare(v, Var v)`) are excluded by the "exactly one
   `Declare`" rule.

**Expansion** is `expand` with the captures left as they are: they are the caller's own variables. Captures by value are only those
not changed after the capture (`Var::changed`), so the value at the call is the value in the object.

## Measure before building

`DYIGO_INLINE_STATS` counts, for goopg and for the standard library:
- the candidate calls;
- those whose closure allocates (`New`, heap `SliceLit` or `Closure`, `MakeSlice`, `Append`, `Concat`, conversions to strings).

Only the second kind can gain anything over what LLVM already does. **If they are few or cold, the item stops here.**

## Tests (if built)

tests/diff:
- a local closure called in a loop, with captures by value and by reference;
- a closure that returns a closure;
- nested closures;
- a call through a copy of the variable;
- per-iteration loop variables;
- panics whose tracebacks name the closure;
- a closure assigned twice, which is not inlined.

Also goopg's allocations and instructions, and ck2.

## Review

An agent reviewed this design with probes against gc. Heap allocations per call:

| Case | gc | dyigo |
|---|---|---|
| a closure returning `&T{}`, used in the caller | 0 | 1 |
| a closure returning `"k" + strconv.Itoa(x)` (gc's 32-byte buffer) | 0.99 | 1.99 |
| a closure storing `&T{}` into a captured variable | 0 | 1 |
| appends to a captured slice | 2 | 2 |
| `sort.Slice` with a closure argument | 3 | 3 |
| static functions doing the same | as gc | as gc |

**Why.** Escape analysis solves closures in the same group as their outer function. So the variants that let a callee allocate in
its caller's frame (`Storage::Caller`) are never tried for closure calls.

**How common.** A few dozen sites in the standard library, almost none on hot paths; the 626 candidates in goopg are cold.

**What the full design would cost.** Giving closures their real cost changes inlining decisions for every function with inlined
closures, a global change with its own risks. A closure that calls its outer function needs a rule.

**Recommendation.** Drop the item, or build a narrow version: a variable called once, a closure that allocates, and no change to the
cost of other functions.

## Narrow version

A call through a local variable `v` of `c` is expanded like a static call of `g` when:
- `v` is declared once in `c` with `Closure(g)` or `Func(g)`, and `g.outer` is `c`;
- `v` is neither reassigned nor address-taken;
- `v` is called exactly once (`go` and `defer` of it are not calls);
- `g` is inlinable by the usual rules (no `defer`, `recover`, `go` or `select`);
- its real cost is at most `2 * MAX_COST`;
- its body allocates: `New`, a slice literal, `Concat`, a closure, a conversion, `MakeSlice`, `Append` or a map.

Captured variables keep their identities, since they belong to `c`. The parameters, results and locals of `g` are copied. Closures
inside `g` are copied with `c` as their outer function.

Costs of other functions do not change: an `Inlined` statement for such a closure counts its body, not 2, so that its outer
function does not look cheaper than it is.

## Result

**A second count of calls.** The call of a closure in a loop appears twice: loops get a second version without checks of bounds
(bounds.rs) before inlining. So "called once" became "at most two call sites". Calls that devirtualisation already made static
(`Callee::Static` of the closure) count as well.

Heap allocations per call, with the review's probes:

| Case | before | after | gc |
|---|---|---|---|
| a closure returning `&T{}` | 1 | 0 | 0 |
| `"k" + strconv.Itoa(x)` | 1.99 | 0.99 | 0.99 |
| a store of `&T{}` into a capture | 1 | 0 | 0 |

**Checks.**
- tests/diff/closure_inline.go: captures by value and by reference, nested closures, a copy of the variable, per-iteration
  variables, a closure assigned twice (not inlined), a panic in the closure. It matches gc at -O0 and -O2 and under GC stress.

goopg:

| Measure | Result |
|---|---|
| Closures inlined | 100 |
| Text | 0.08 % larger |
| `pgbench -S` | the same |
| TPC-H, geometric mean of times | 0.99 |
| ck2 | passes |
