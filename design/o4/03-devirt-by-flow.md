# O4.3 Devirtualisation by the flow of types

Status: dropped after review of the payoff (see "Review"); an experiment with `MAX` = 4 instead. Item 3 of "O4" in TODO.md.

## Now

`crates/inline/src/devirt.rs` replaces calls of interface methods with direct calls (guarded by a comparison of the type word) when few
types can be in the interface: the candidates are all the types that have the method and are converted to some interface anywhere in the
program (`implementers`), at most `MAX` = 3, or one hot one from a profile. In goopg, 5290 calls of interface methods have: none 36,
one 655, two 243, three 201, four 1426, more the rest (TODO.md, O1). The hot ones, `executor.Operator.Next`, have 78 candidates.

## Idea

A flow analysis that tracks, per interface-typed variable, field (by struct type and field), parameter, result, slice element and map
value, the set of concrete types that can reach it from conversions, as a fixpoint over the whole program (like a type-based points-to
analysis, "variable type analysis"); calls whose receiver set is small get the direct calls.

## Question for the review

Before a design: is there a payoff for goopg under `pgbench -S` and TPC-H? Which hot interface calls (from the CPU profile) have many
candidates today but few by flow? The operators of the executor form trees where each field `child Operator` can hold any operator, so
flow would not narrow those; but other calls (expression evaluation, `Datum` methods, catalog interfaces, `io.Reader`/`Writer` in the
protocol) might.

## Review

An agent located the interface calls in the profile of `pgbench -S` (by addresses, without call graphs) and in a CPU profile of TPC-H.
All indirect call sites of goopg together hold 0.27 % of the cycles, the wrappers of methods (`$iface`) 0.67 %: under 1 % even if every
call were direct. The hot ones by weight are `executor.Operator` (78 candidates) and `optimizer.Node` (65), trees whose fields can hold
any node, which flow does not narrow; `io.Reader`/`Writer` cost their system calls. What flow could narrow is `catalog.Catalog`
(4 candidates, about 0.4 %, wrappers that forward to an embedded catalog). A whole-program fixpoint for that is not worth it; raising
`MAX` from 3 to 4 covers it and is measured instead.
