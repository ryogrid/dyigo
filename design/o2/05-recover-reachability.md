# O2.5 Deferred interface methods and func values that cannot recover

Status: reviewed (see "Review" at the end), being built. Item 5 of "O2 Optimisations at the level of Go" in TODO.md; section 4 of
design/go-appricable-optimization-methods.md (panic/recover reachability). It continues O2.1 (01-defers.md).

## Now

O2.1 leaves out the checkpoint of a frame none of whose deferred calls can recover. For a deferred call of an interface method whose
targets are not all known (`Program::targets`), or of a func value, `crates/emit/src/defers.rs` assumes that it can recover, so

```go
defer rows.Close()   // rows is an interface
defer cleanup()      // cleanup is a variable
```

keep the checkpoint, with all its costs.

## Idea

Whether a call can recover does not depend on which target it reaches, but on whether *any* possible target contains `recover` (has a
token) or forwards the handshake (wrappers, reflect). The whole program is known:

- **Interface method `m` of interface type `I`.** Its targets are among the methods named `m` with the signature of `m` of all types that
  can be in interfaces (`Program::methods`, `IfaceMethod::func`, the functions that take the data word). If none of them may recover
  (`recovers` of defers.rs, which follows `wrapper_of`), the call cannot recover.
- **Func value of type `F`.** Its targets are the functions whose value the program takes with a type whose underlying type is `F`:
  `ExprKind::Func`/`Closure` in code and `Data::Func` in static data, collected again after inlining, since this set must be complete.
  Left out are function literals that are only the closure of a `Stmt::Defer` or `Stmt::Go` (deferred and go thunks, and
  `defer func() { recover() }()`, which nearly every program has) and those only called where they are written: their value is never stored.
  Method values and method expressions are closures or wrappers in TIR and count like others. If no function of the set may recover,
  the call cannot recover.

Other targets can only come from reflection, and then the rule is coarse:

- If the program can look up methods by reflection (some `IfaceMethod` has `direct`, which is what keeps `Type.Method` working,
  or `reflect.Value.Method`/`MethodByName` is compiled), `Type.Method(i).Func` and method values made by reflection reach methods: then
  func values may recover if any method of the program may recover.
- If `reflect.MakeFunc` is compiled, its stubs forward the handshake to the implementation: func values may recover if any function of
  type `func([]reflect.Value) []reflect.Value` may recover, and for simplicity: if `reflect.MakeFunc` is compiled at all.
- `reflect.StructOf` only copies existing methods with their name and signature, which the sets of interface methods contain already.
- C cannot make Go func values. A func value converted to another func type with `unsafe` is not followed; no deferred use of that
  exists outside the runtime.

"Compiled" means: a function of that symbol is in the program and not `unused`; references through interfaces would not be seen by a
search for static calls.

## Where

`defers::analyse`: before the walk, compute the set of (name, signature) of interface methods that may recover and the set of func types
whose values may recover, and the reflect conditions. Then `Callee::Method` and `Callee::Value` in thunks use them instead of "can recover".
The emitter also leaves out `rt_defer_callee` for such callees, as for static ones.

## Tests

tests/diff/defers.go has interface methods, func values, method values and `reflect.MakeFunc` that recover, all of which must keep working.
A new tests/diff/defers2.go has none of these: interface methods and func values deferred where nothing of their kind recovers, next to a
directly deferred `func() { recover() }()`; the IR check: no `rt_checkpoint`. The cases test9reflect2 to test14reflect2 of
`test/recover.go` (`Type.Method(i).Func` deferred) are in the suite of `test/`.

## Review

An agent reviewed the first version. Taken in: `reflect.Type.Method(i).Func` gives func values of methods, which the first sets missed
(test9reflect2 of test/recover.go); a test for "the program refers to X" by static calls misses calls through interfaces, so compiled
symbols are used; `defer func() { recover() }()` would have put a recovering `func()` into every program; the set of func values must be
collected on the final code. It also found that method values (`x.M`) and method expressions do not forward the handshake today, unlike gc:
`f := x.M; defer f()` cannot recover in `M`. That is an error of its own, kept as an open item in TODO.md.
