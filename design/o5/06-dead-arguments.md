# O5.6 Dead arguments and unused results

Status: reviewed; signatures are not changed. Built instead, with O5.5: callers pass zero for parameters the callee never reads (see
design/o5/05, "Result"). Item 6 of "O5" in TODO.md. Catalogue sections 7 and 11: dead
argument elimination, unused return value elimination.

## Now

LLVM's DeadArgumentElimination works on functions of internal linkage only (about a fifth). Other functions keep all parameters and
results, and every caller passes and receives them.

## Measured on goopg (after inlining)

Among the 22 368 functions whose callers are all known (`callers::known_callers`, design/o5/05) and that have calls:

| Count | Number |
|---|---|
| Unused parameters | 1 001, in 944 functions |
| Functions whose results no caller uses | 2 (24 calls) |

An unused parameter costs its caller at most one move into an argument register or onto the stack, and nothing in the callee.

## Design (if built)

- **The change.** Remove unused parameters from the LLVM signature of functions with only known callers, and drop the arguments at
  every static call. The TIR stays; emit skips the parameter when it builds the declaration, the definition and each call.
- **Results.** For the 2 functions whose results nobody uses, the same.
- **What else must follow.**
  - the symbols of declarations in other modules;
  - the importable copies;
  - the cache keys, which follow the IR text;
  - any place that builds a call from a function's TIR signature: thunks, `go` and `defer` wrappers, and the `Forward` and
    `wrapper_of` paths. These are excluded by `known_callers` only if they hold the function as a value; static calls from
    wrappers must be rewritten too.

## Recommendation

Not worth building. 944 functions lose one register move per call each. The change touches every place that emits a call or a
signature, and a missed one is a miscompilation (a mismatched signature). The same count, with constant arguments, goes to O5.5
instead.
