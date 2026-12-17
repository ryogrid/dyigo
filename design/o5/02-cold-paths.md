# O5.2 Cold paths cheap for the inliner

Status: reviewed; built as in "Design after the review" at the end. Item 2 of "O5" in TODO.md. Catalogue section 11: partial inlining (inlining fast paths while
treating slow and panic paths as cheap).

## Now

dyigo's inliner (crates/inline/src/lib.rs, `Cost`) counts as gc's does, for a syntax tree before inlining, with a budget of 200
(`MAX_COST`, more than twice gc's 80).

- **What counts.** Every node of a statement or expression counts about 1. A call of a function that is not inlined counts 57
  (`CALL`, as gc), and one of an inlinable function counts its cost plus 2.
- **What follows.** A single error path such as
  ```go
  if err != nil {
      return nil, fmt.Errorf("parse %q: %w", s, err)
  }
  ```
  costs about 70: the call, the conversions of its arguments to interfaces, the slice of them. Two such paths, or one with a
  `panic(fmt.Sprintf(...))`, put an otherwise small function over the budget.
- **What it costs.** The function is then not inlined before escape analysis, so what it allocates for its caller goes to the heap,
  and calls in a loop stay calls. LLVM may still inline it later, but too late for escape analysis.

gc's inliner has the same weakness; its experimental `inlheur` (off by default) gives scores to panic and error paths.

## Design

**Cold branches.** In `Cost::stmt`, a branch of an `If` is cold if:
1. it ends with a `Panic` or a `PanicRangeState`, or with a call of a function that never returns (`runtime.gopanic`, `panic*`
   helpers of the runtime, `os.Exit`, `log.Fatal*`, functions whose body itself ends every path in a panic, as far as known);
2. or it is the then-branch of a condition `x != nil` where `x` has type `error` (or `nil != x`), and it ends in a `Return`.

   This is the shape of `if err != nil { return ..., wrap(err) }`. Only the then-branch counts, and only when the condition is
   exactly that comparison: no `&&`/`||`, no other condition.

**Counting cold branches.** Statements and expressions count as now, except that:
- a call counts 2, plus the cost of its arguments;
- the whole branch counts at most `COLD_MAX` (16).

Possible inlining stays as now: `Go`, `Defer`, `Recover` and `Select` still forbid it wherever they are.

**Effects.**
- **More inlining.** A function with up to a few error or panic paths around a fast path of up to about 150 is inlined. The cold
  code is copied into each caller; LLVM places it out of the hot path (panics are `cold` calls).
- **Code size.** It grows by the copies. Inlining stays bounded:
  - by `MAX_COPIES` for bulky functions;
  - by the cost cap of functions in big callers (`MAX_COST_IN_BIG`), which keeps the full cost there, so that huge functions do
    not grow by cold code;
  - by the cap on each cold branch.

**Not done.**
- Outlining the cold code into a function of its own: LLVM's hot/cold splitting would do it, but it is not in the default pipeline,
  and the copies are cold anyway.
- Branch weights for error branches.

## Measures

1. **A count.** For goopg, with `DYIGO_INLINE_STATS=1` (new), the number of functions whose cost drops from above 200 to 200 or
   less, and the calls inlined in addition.
2. **goopg.**
   - `pgbench -S` and TPC-H: instructions and cycles (`ipt.sh`, `both.sh`);
   - text size of the binary;
   - cold build time (`DYIGO_TIMES`);
   - heap allocations per transaction (`DYIGO_ALLOCS` or the memory profile), which should drop if escape analysis keeps more on
     the stack.
3. **A micro-benchmark** with a constructor that returns `(*T, error)` and has two error paths, called in a loop: the `T` stays on
   the stack after the change.
4. **ck2**, with the cost-sensitive tests of tests/diff and tests that check inlining decisions, if any.

## Risks

- **Size and compile time** may grow more than expected; the count of measure 1 tells before building, and `COLD_MAX` can be lowered.
- **Panic tracebacks** keep their frames for inlined functions, as now.
- **Escape decisions** change for functions now inlined. That is the purpose, but the ratchets and GC stress have to pass.

## Review

An agent reviewed this design, with a cost probe over 20 packages of the standard library. Its findings:

1. **The caps the design relied on do not apply.**
   - `MAX_COPIES` only limits bulky functions, and a function with an `error` result is never bulky.
   - There was no undiscounted cost to use for big callers.
2. **The real size is unbounded.** A cold branch counted 16 whatever it contained: loops, many calls, callees inlined into it.
3. **Calls should not be inlined inside cold branches.** Otherwise `errors.New` and wrappers are expanded there and copied to every
   caller, and the `cold` attribute of `fmt.Errorf` and the like is lost. gc's experimental heuristics even make panic paths more
   expensive.
4. **The condition was named wrongly.** `err != nil` is `Unary(Not, IsNil(err))` after lowering. `return a, err` becomes temporaries,
   assignments to the result variables, then `Return`, so "ends with `Return`" is robust. Switch cases are not `If` branches, and
   functions with `defer` are never inlined.
5. **The rule was too narrow.** The common shape in strconv, net/netip, encoding/hex and net/http is
   `if len(s) == 0 { return 0, syntaxError(...) }`. Of 676 functions over the budget in the probe:
   - 28 come under it with the `err != nil` rule;
   - 47 with a rule on the error result;
   - about 4 to 7 %, so the gain will be modest.
6. **`panic` already costs 1.** `runtime.throw` should keep its cost and the runtime be left out. A "never returns" analysis does
   not exist yet; `runtime.Goexit` (`t.Fatal`), `os.Exit` and `log.Fatal*` need a list.
7. **Copies of error paths are not cold for LLVM** unless they panic or call functions of the emit `COLD` list.

## Design after the review

**Cold branches.** A branch of an `If` in a function outside the runtime packages is cold if either:
- it ends with `Panic`, `PanicRangeState`, or a call of a function that never returns. These are computed bottom-up: a function
  whose body has no `Return` and ends in such a statement, plus `os.Exit`, `runtime.Goexit` and `log.Fatal`, `Fatalf`, `Fatalln`;
- or it ends with `Return` after assigning, to the last result variable, of type `error`, a value that is not `Zero`. The value
  may also be a temporary declared from such a value.

The condition of the `If` always counts in full.

**Counting.**
- A cold branch counts `min(cost, COLD_MAX)` with `COLD_MAX` = 16. This holds only if its own cost is at most 150 and it has no
  loop; otherwise it counts in full.
- Each function gets two costs: the discounted one, which decides inlining in ordinary callers, and the undiscounted one.
- A function is inlinable only if its undiscounted cost is at most twice `MAX_COST`.
- Big callers (`MAX_COST_IN_BIG`) and hot calls (`MAX_COST_HOT`) use the undiscounted cost.

**No inlining inside cold branches** of the function that is being inlined into. They stay calls.

**Copies.** A function whose discounted cost is within the budget but whose undiscounted one is not is limited per caller like a
bulky one: at most `MAX_COPIES` call sites in one component.

**Counter.** `DYIGO_INLINE_STATS=1` prints the number of functions that only the discount makes inlinable, and how many calls of
them were inlined.

**Not done.**
- Switch cases, which are not `If` branches.
- Branch weights for error branches.
- Outlining.

## Result

goopg:

| Measure | Result |
|---|---|
| Functions inlinable only through the discount | 193 |
| Calls of them inlined | 624 |
| Text | 0.5 % smaller, since nothing is inlined into cold branches any more |
| Cold build time | the same (95 s) |
| `pgbench -S`, instructions per transaction | 0.5 % fewer |
| `pgbench -S`, cycles | within the noise |
| TPC-H, geometric mean of times | 0.97 |
| ck2 | passes |

A constructor `newT(a, b int) (*T, error)` with three error paths, called in a loop: 0 heap allocations per call instead of 1. gc
makes 1.
