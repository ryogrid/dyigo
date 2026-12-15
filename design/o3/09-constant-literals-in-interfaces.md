# O3.9 Constant composite literals converted to interfaces

Status: reviewed (see "Review" at the end), being built. Item 9 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 01 #25.

## Now

Converting a value to an interface needs memory for the data word unless the type is direct. `iface_data` (crates/emit/src/expr.rs) points
at read-only data when the value is a constant (`x.is_const()`: numbers, strings, booleans), at `@go.zero` for zero values and at
`@rt_small_ints` for bytes. A composite literal whose parts are all constants, such as `any(P{1, 2})` or `fmt.Println(Point{1, 2})` or
`err = ErrorCode{Code: 42}` for a value type, is evaluated and copied into new heap memory (`mallocgc`). gc points at read-only data
(`isStaticCompositeLiteral` and `dataWord` in walk/convert.go and order.go).

## Idea

In the `ToIface` arm of the emitter, before the value is evaluated: if `x` (through conversions) is an `Aggregate` (a struct or array
literal) whose parts are all constant (`Expr::data()` is `Some`), the data word points at a read-only global with its contents, made as
`literal(t, parts, true)` makes the read-only data of literals (named by contents, so equal literals share it); if all parts are zero, at
`@go.zero`, as for other zero values. Up to 4 KB (`MAX_COPY` of design/o2/03), so that a large literal does not move into the binary.

The data word of an interface is never written: the value in an interface can only be copied out (type assertions, reflect's `Value`
of an interface is not addressable, `reflect.Value.Set*` panics on it). The constant global stays in read-only memory, so a write would
fault, which is the same exposure as for the constants that `iface_data` already shares.

## Tests

tests/diff: struct and array literals of constants converted to `any`, to `error` (a value type with an `Error` method), passed to
`fmt.Println`, compared with `==` (including after the conversion), used in maps as keys of type `any`, nested literals, with string
fields, with a field that is not constant (allocates as before); `testing.AllocsPerRun`-style count through `runtime.ReadMemStats`: no
allocations for the constant cases. The test suites; instructions and allocations of goopg.

## Review

An agent reviewed the design and found nothing incorrect: the data word of an interface is only read (method wrappers of value
receivers pass it as `readonly`, reflect does not make such values addressable, decoders need pointers), big zero values already point at
the constant `@go.zero`, and only static pointers (strings, static closures) can be in such literals. Taken in: the test before the value
is evaluated; empty literals (`T{}`, an `Aggregate` without parts, which allocates today) to `@go.zero`; a limit on the size.

Payoff for goopg: none on the paths measured. Built with an instrumented dyigo, goopg has 120 such sites, almost all on error, panic or
init paths of the standard library, and one in goopg (`opClassRef{}` in the parser, for DDL). Built because it is small and matches gc
for general programs (`fmt.Println(P{1, 2})`, errors of value types).
