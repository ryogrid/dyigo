# O3.6 Closures called through a variable, inlined

Status: reviewed; postponed after items 8 to 10, since goopg gains nothing (see "Review"). Item 6 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 03 #4.

## Now

dyigo's inliner (crates/inline/src/lib.rs, `Inliner::stmts`) expands only `Callee::Static` calls. In

```go
less := func(i, j int) bool { return a[i].k < a[j].k }
for ... { if less(i, j) { ... } }
```

`less(i, j)` is a `Callee::Value(Var less)`. The escape analysis later makes it `Callee::Known(f, ..)` (one possible target), and LLVM
may inline it, but only after the escape analysis: what the body allocates and what flows through its captures is decided as for an unknown
call, the closure object exists (on the stack), and LLVM often cannot see the code pointer through it. gc inlines such calls
(`inlCallee` via `ir.StaticValue`, with twice the budget for closures and 800 for a closure called once).

## Idea

In `Inliner::stmts`, a call `Stmt::Call { callee: Callee::Value(Var v), .. }` (or `Known`) is expanded like a static call of `g` when:

- `v` is a local of the caller (owner = caller), not reassigned, not address-taken, declared `Declare(v, e)` where `e` is
  `Closure(g)` or a static function `Func(g)`, or `Var w` of another such variable (copies of temporaries, as inlined calls that return
  a closure leave them: `r := func..{}; v := r`);
- `g` is a closure whose `outer` is the caller (or the caller's copy, for closures copied by `Inliner::closure`), so that its captures are
  variables the caller can name: its own locals, or captures of the caller itself;
- `g`'s cost is within the budget for its call site (the normal one; twice as gc for closures), `g != caller`, and `g` does not refer to
  itself (a closure that calls itself goes through a reassigned variable, which is excluded anyway).

Expanding a closure is `expand` with the captures left as they are: the body refers to captured variables by their `VarId`s, which are the
caller's variables. By value captures are only those not changed after the first capture (`Var::changed`), so the value in the variable
at the call is the value in the closure object. By reference captures are the same variable. The parameters, results and locals of `g`
are copied as for any inlined function; closures inside `g` are copied with the caller as their outer function (`Inliner::closure`).

The `Declare(v, Closure(g))` stays: if nothing else uses `v`, the escape analysis gives the object no use (and the emitter drops the
stores); `g` stays for other uses.

Not inlined: calls through a captured variable from another closure (the captures would not be the caller's), calls through fields or
parameters, `go` and `defer` of the variable, and calls in a closure of a variable of its outer function.

## Tests

tests/diff: a local closure called in a loop, with captures by value and by reference (modified by the closure and after it), a closure
returning a closure, nested closures inside the inlined one, a closure called through a copy, a closure in a loop that captures the loop
variable (per-iteration variables of Go 1.22), recover and defer inside the inlined closure (not inlined if it has defer, as for functions),
panics with tracebacks naming the closure (`main.f.func1`), a closure assigned twice (not inlined). The test suites; instructions and
allocations of goopg.

## Review

An agent reviewed the design. Gaps to fix before it is built: closures have no cost (`costs` is set only for the root of a component,
and `Cost::stmt` counts an `Inlined` closure as 2, which would make its outer function look cheap); closures are processed after their outer
function in a component, so the copy would not have the closure's own inlining; calls exposed by an expansion (a closure returned by an
inlined call, the yield inside an expanded iterator) are never revisited, since `stmts` does not go into `Inlined` bodies; a variable can be
declared more than once (loop variables in `post`, `Declare(v, Var v)`).

It also corrected the motivation: the escape analysis already resolves local function variables with one target and makes the calls
`Known`, which are emitted as direct calls that LLVM inlines and through whose stack closures SROA forwards the stores. What TIR inlining
adds is only for allocations in the closure that flow to the caller.

Payoff for goopg: 626 such call sites, none on the paths of `pgbench -S` or of TPC-H per row except new groups of aggregations (already
direct calls) and the bounds of range scans (a case excluded here); range-over-func appears 7 times, none hot. Its real use is
range-over-func together with item 7. Postponed.
