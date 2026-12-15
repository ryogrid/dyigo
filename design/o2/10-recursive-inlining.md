# O2.10 Recursive functions inlined once

Status: reviewed (see "Review" at the end), being built. Item 10 of "O2 Optimisations at the level of Go" in TODO.md; section 11 of
design/go-appricable-optimization-methods.md (limited inlining of recursive functions).

## Now

`crates/inline/src/lib.rs` computes the cost of a function only if no function of its strongly connected component refers to it
(`!c.iter().any(|g| refers(..., f))`): a recursive function is never inlined, not into other functions either. LLVM does not inline
them either: its inliner gives up on any callee that calls itself. So they are never inlined in dyigo. gc, since go1.25, does inline them
(`CanInlineFuncs` in cmd/compile/internal/inline/inl.go): into other functions, once into themselves, and across mutual recursion, and stops
repetition in `mkinlcall`. So here dyigo is behind gc.

Typical cases: walks over trees and expressions (`func contains(e Expr, ...) bool { ...; return contains(e.Left) || contains(e.Right) }`),
helpers that recurse only in a rare case (`func unwrap(e) { if x, ok := e.(*Paren); ok { return unwrap(x.X) }; return e }`), and
small recursive constructors.

## Idea

1. **Into other functions.** A function that is alone in its component (with its own closures) and that no *other* function of the
   component refers to gets a cost like any other, and calls of it from other functions are inlined under the usual budget, unless the
   function is "bulky" (`is_bulky`: inlining saves little more than the call), and never by the larger budget for hot calls. The recursive
   calls in the copy stay calls of the function: the costs of a component are set only after all its bodies are done, and copies are not
   inlined into again, so this cannot repeat.
2. **Into itself, once, and mutual recursion,** as gc does: not done, on purpose, for code size; LLVM does not do it either.

Functions of mutually recursive components (more than one function referring to each other) keep the current rule: their costs are
computed only after the whole component, and inlining one into another could repeat without end.

The escape analysis sees the copy in the caller, so that the first level of a recursive constructor may allocate on the caller's stack.

## Where

`inline` in crates/inline/src/lib.rs: the condition for computing the cost becomes "no *other* function of the component refers to it";
`Inliner::stmts` keeps `f != caller`. The copy (`expand`) renames variables and labels as for any function; its recursive call is a
`Callee::Static(f)` of the original.

## Tests

tests/diff: a recursive walk over a tree, a rare recursion, a recursive function returning a new object, and mutual recursion (unchanged),
compared with gc; tracebacks through an inlined recursive function (`runtime.Callers` shows the inlined frame, as gc would show the call);
a panic in the inlined copy. The test suites; the instructions of goopg; its compile time and size.

## Review

An agent reviewed the first version. It corrected the premise: gc of this version inlines recursive functions (once into themselves too),
and LLVM never does, so dyigo was behind; the right guard against repetition is the order of work, not `f != caller`; bulky functions
(walkers that return a bool) gain nothing, and hot calls should not copy large recursive functions. Expected payoff: small (helpers like
`unwrap` and `splitConjuncts`); about 63 small self-recursive functions in goopg; no measurable gain expected in TPC-H.
