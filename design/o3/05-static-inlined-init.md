# O3.5 Static data through inlined calls

Status: dropped after review: nothing to gain for the workloads measured (see "Review"). Item 5 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 01 #56b,
03 #33.

## Now

`package_init` (crates/lower/src/lib.rs) makes a package variable static data when its initialiser lowers to a static expression without
statements before it (`static_data`, crates/lower/src/stat.rs: constants, literals, addresses of globals, `&T{...}`). An initialiser with a
call, such as

```go
var ErrNotFound = errors.New("not found")
var EOF = errors.New("EOF")     // io
```

runs in the init function: an allocation and a store at start-up, and the variable is written, so design/o2/03 cannot make it constant
and every `err == io.EOF` loads it. gc inlines the call during static initialisation (`staticAssignInlinedCall` in
cmd/compile/internal/staticinit/sched.go) and, when the inlined body is a static value, emits data.

## Idea

After dyigo's inliner (crates/inline), before the escape analysis: for each package init function, a pass over its top-level statements in
order, simulating straight code:

- `Inlined { body }` and `Block`s whose statements are only `Declare(v, e)` / `Assign(Var v, e)` / `At` and a final assignment of the
  result variable, with `e` static after substituting the values of variables already seen (parameters of the inlined call are `Declare`s
  of their arguments), and no control flow;
- followed by `Assign(Some(Global g), Var r)` (or a static expression directly), where `g` is assigned nowhere else in the program and its
  address is not taken (the facts that design/o2/03 already computes, `readonly.rs`);

are removed and `g.init` gets the static data, built as `static_data` does (new hidden globals for the objects that `&T{...}` points to).
The init function keeps all other statements, in order.

**Order.** Moving an assignment to static data makes the variable set before any init code runs. Code that ran earlier and read the
variable would have seen zero; Go's initialisation order rules out reading a package variable before it is initialised through
dependencies, but not through reflection or unsafe; gc does the same transformation and has the same exposure. To be safe, a variable is
moved only if no statement of the init function before its assignment refers to it, and only for statements reached on every path (the
top level, no `goto`).

**Allocation.** `errors.New` allocates; static data is one object per variable, as the allocation would give, and its identity is only
compared. The objects are not on the heap; pointers to static data are already common (literals).

The result: the variables become read-only, and design/o2/03 makes them constants with `available_externally` copies, so `err ==
io.EOF` compares with constants, and start-up does fewer allocations.

## Tests

tests/diff: package variables set by inlinable constructors (`errors.New`, a local `func newT(x int) *T { return &T{x} }`, one with a
string concatenation of constants, one returning a value struct), compared with `==` and printed; a variable read in an earlier
initialiser through a function (must keep the order); one assigned again later (not moved); `errors.Is` with them; their identities
distinct. IR check: no call in the init function for them, and the global constant. The test suites; instructions of goopg; start-up.

## Review

An agent reviewed the design and measured what it would apply to. goopg has about 113 package variables set by `errors.New`; the only
one read on paths that run per row is `executor.EOF`, and most loops test `err != nil` first: where `err == EOF` runs per row, a constant
saves one load from the L1 cache. `io.EOF` is compared once per message at most. Start-up allocations would drop (about 400 objects of
16 bytes), which is not measured, and the hidden objects would become writable roots instead.

It also found what the build would have had to handle: substituting expressions would duplicate objects (`P{p, p}` from one `&T{}`;
each variable's data must be built once, as gc refuses arguments used twice); the inlined code is a chain of `Declare`s of parameters,
`Inlined { Block }`, `At` and temporaries before the `Assign` of the global, all to be consumed and checked for other uses; the machinery for
hidden globals lives in the lowering only; `New(Zero)` must stay excluded. And it confirmed that the objects pointed to stay writable
(readonly.rs treats every target of static data as written) and that the order of initialisation is exposed as with gc.

Not built: the cost is moderate and nothing measured would change.
