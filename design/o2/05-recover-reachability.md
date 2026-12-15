# O2.5 Deferred interface methods and func values that cannot recover

Status: design, to be reviewed. Item 5 of "O2 Optimisations at the level of Go" in TODO.md; section 4 of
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
  `ExprKind::Func`/`Closure` in code, `Data::Func` in static data (the same collection as `values` in crates/inline/src/devirt.rs), and
  method values and expressions, which are closures or wrappers in TIR. If none of them may recover, the call cannot recover.

Other targets can only come from reflection:

- `reflect.MakeFunc` makes func values whose code is a stub that forwards the handshake (`forwardRecover`); method values made by
  reflection forward it too. If the program refers to `reflect.MakeFunc`, `reflect.Value.Method` or `reflect.Value.MethodByName`
  (the same test of references as for `reflect.StructOf` in devirt.rs), func values may recover.
- `reflect.StructOf` can make types with promoted methods. If the program refers to it, interface methods with unknown targets may recover.
- C cannot make Go func values.

## Where

`defers::analyse`: before the walk, collect the functions whose value is taken, by underlying type, and the methods by name and
signature; the reflect tests. Then `Callee::Method` and `Callee::Value` in thunks, and `direct` defers of a func value, use them instead of
"can recover".

## Tests

tests/diff/defers.go gets: an interface method deferred where no implementation recovers and where one does (in another type of the
program, never stored in the deferred variable); a func value deferred where no function of its type recovers and where one does; a
program part that uses `reflect.MakeFunc` for a func type with `recover` in its implementation. The IR check of O2.1 for the first cases:
no `rt_checkpoint`.
