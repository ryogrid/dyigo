# O3.10 Equality of interfaces without the interpreter

Status: reviewed and rescoped to interfaces (see "Review"), being built. The first version, for structs and arrays, follows. Item 10 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 01 #33.

## Now

`compare` (crates/emit/src/expr.rs) compares structs and arrays inline when `equal_parts` splits them into at most 4 parts (runs of
memory, floats, strings) and none is an interface. Otherwise both operands are copied to the stack and `rt_eq` (crates/rt/src/types.rs)
walks the type descriptor at run time: field by field, with indirect recursion for arrays and nested structs. The equality functions of
type descriptors, used by maps (keys), interfaces (`efaceeq`) and reflect, are the generated `equal_func` for the same types, and for all
others `rt_type_equal`, which calls `rt_eq`. In profiles of goopg under TPC-H `rt_eq` and `rt_type_equal` take 0.66 % of the cycles
(pgbench -S: 0.12 %), from map keys and comparisons of structs with more than 4 parts or with interfaces.

gc generates an equality function for every such type (`geneq` in reflectdata/alg.go) and calls it with the addresses of the operands
(`walkCompare` in walk/compare.go); inline only up to 4 parts.

## Idea

`equal_func(t)` generates a function for every comparable struct or array type that is not regular memory, of any size:

- the parts of `t` in source order, split at the parts whose comparison can panic (interfaces, and structs or arrays containing them),
  as `rt_eq` does and the specification requires (fields compared in source order, stopping at the first difference: a later
  interface field must not panic if an earlier field differs);
- within a run that cannot panic: memory runs and numbers first (one `memcmp` or load and compare per run, merged across fields as
  `equal_parts` does), then floats and complex numbers, then strings (lengths of all strings of the run first, then their bytes), as gc;
- interfaces: the type words compared, then `runtime.efaceeq`/`ifaceeq` (which panics for uncomparable dynamic types) on the data
  words, as gc;
- arrays of more than 4 elements that are not regular memory: a loop over the elements calling the element's own function (or its
  inline parts when small), as gc's `geneq` loops;
- nested structs: inline, as parts.

The function has the signature of the descriptor's equality (`ptr nest, ptr p, ptr q -> i8`) and is named by the description of its
parts, so types with the same parts share it (as now). The descriptor points at it directly instead of `rt_type_equal`.

`compare` for structs and arrays: inline as now when `equal_parts` gives at most 4 parts without interfaces; otherwise a call of
`equal_func(t)` with the addresses of the operands, taken in place when they are places (no copies), spilled otherwise.

`rt_eq` stays for reflect and the runtime where they call it (if they do), and for types the emitter has no descriptor for.

## Tests

tests/diff: `==` and `!=` of structs with 5 to 40 fields of mixed kinds (ints, floats with NaN and -0, strings of equal and different
lengths, nested structs, arrays of strings, blank fields `_`), arrays of 5 and 1000 structs, structs with interface fields holding
comparable values, uncomparable values (panics, also only when earlier fields are equal), nil interfaces; the same types as map keys
and in `any` compared with `==`; `reflect.DeepEqual` and `reflect.Value.Equal` on them. The test suites; instructions of goopg in
`pgbench -S` and TPC-H; the share of `rt_eq` in the profile.

## Review

An agent reviewed the first version. It found that the figure of 0.66 % came from a profile taken before `equal_func` existed (commit
ad8f55b): most of it was `map[RelFileNode]`, which the generated functions now handle. In the current profile of `pgbench -S`, structs and
arrays account for about 0.1 %, and `rt_iface_eq` for 0.37 %: `==` of interfaces (`Node`, `Expr` in the optimizer) and keys of type
`map[Expr]`, `map[Node]`, whose descriptors use `rt_type_equal`, which interprets. It also found two errors the first version would have
made: sorting strings last over the whole struct would compare an interface before an earlier string; and `describe` names an `any`
field and an `error` field alike, so their functions would collide. And the polls of generated loops in code of the runtime.

## Rescoped: interfaces

1. **`==` of interfaces inline** (`compare`): after the type words agree (the itab's type for non-empty interfaces, as now): a nil type
   gives true; a type with `DIRECT_IFACE` in its flags (pointers, and values holding one pointer) compares the data words; otherwise the
   type's own equality function is called through its descriptor (`Equal` at offset 24, a closure: the generated `type.eq.*`, or
   `rt_type_equal`), and a null `Equal` calls `rt_iface_eq`, which panics for the uncomparable type. goopg's `Node` and `Expr` hold
   pointers, so they take the inline path.
2. **Descriptors of interface types** get a generated equality function (`type.eq.eface` and `type.eq.iface`, two in all) that loads
   both values and does the same inline comparison, instead of `rt_type_equal`. Maps with interface keys use it.

Structs and arrays with more parts stay with `rt_eq` for now (about 0.1 %); hashing of interfaces too.

## Tests (rescoped)

tests/diff: `==` and `!=` of `any` and of non-empty interfaces holding pointers, ints (not direct), strings, structs of several sizes,
arrays, nil, and uncomparable values (slices, maps, funcs: the panic, also through maps); interfaces as map keys (`map[any]`,
`map[error]`) with such values, including NaN (a key that never matches itself); `reflect.Value.Equal`. The test suites; the share of
`rt_iface_eq` in the profile of `pgbench -S`.
