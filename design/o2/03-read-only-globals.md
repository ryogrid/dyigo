# O2.3 Read-only globals

Status: reviewed (see "Review" at the end), being built. Part of "O2 Optimisations at the level of Go" in TODO.md. Section 11 of
design/go-appricable-optimization-methods.md (global variable read-only promotion, global constant propagation).

## Now

Package variables are LLVM globals in the module "data" (`Emit::program`, `Emit::define`); every other module declares them as
`external hidden global i8`. Initial values that are constant are static data (`Global::init`), others are set by the package's
`init`. So code never sees the value of a variable, even of one that nothing ever changes, like

```go
var hexDigits = "0123456789abcdef"
var table = [256]uint8{...}
var names = []string{"a", "b", "c"}      // the header {ptr, 3, 3}; the array is another global
```

and loads them each time, with checks of the index against a length that is in fact constant.

## Idea

A variable whose value is in static data and that nothing in the program can write is a constant. dyigo sees the whole program,
so it can tell; LLVM cannot, since the module of the variable does not see the code that uses it, and the code does not see the value.

1. Find the read-only globals (below).
2. Define them as `constant` instead of `global` (they go to read-only memory).
3. In every other module that uses one, declare it with its value as `available_externally hidden constant <type> <value>` instead of
   `external hidden global i8`. LLVM folds loads from it there and drops the copy before code generation; references go to the
   definition in "data". The symbols that the value refers to (strings, other globals) are declared in that module as well.

Only the global itself becomes constant. What it points to, such as the array behind a slice, stays writable unless it is itself a
read-only global by the same rule.

## Which globals

A global `g` is read-only if all of these hold, for `g` and for every other `Global` with the same symbol (`//go:linkname`):

- it is not `foreign` (defined by C; all variables of crates/rt are declared with `//go:cgo_import_static` and so are foreign), and
  its symbol does not begin with `runtime.`, `internal/runtime/` or `runtime/` (Go variables are named by their package; a linkname alias
  of a variable of the runtime has the runtime's symbol);
- no function assigns to a place rooted at it: `Stmt::Assign(Some(p), _)` where `p` is `Global(g)` or a `Field`/array `Index` of it;
- no expression takes the address of it or of a part of it: `Addr(...)` rooted at `Global(g)`, `Slice` of it if it is an array, and
  method calls with pointer receivers, which are `Addr`. A pointer could be used to write;
- no static data takes its address (`Data::Addr(g)`, `Data::Part(g, _)`, and `Data::Slice(g, _)`: the arrays behind static slices,
  `pkg.stmp_N` and those of `//go:embed`, are written through the slice, `s[i] = x`, without any `Global(g)` in the code);
- its value is static (`Global::init`), which is the case exactly when no `init` assigns it (the first rule);
- if several `Global`s share the symbol, all count, and the value of a copy comes from the one whose definition is emitted.

Copies in other modules are only for globals of at most 4 KB, so that modules stay small; larger ones are `constant` all the same, which
the declarations in other modules then say (`external hidden constant`), so that LLVM may keep their loads across calls and stores.

Other ways to write memory need an address, which the rules exclude: `reflect` and `unsafe` start from `&g`; `copy` and `clear` work on
slices of it, which `Slice` makes. Atomic operations take `&g`.

The values set by the driver (`runtime.defaultGOROOT`, `internal/cpu.goamd64`) are in the excluded packages or set before emission, so
they are static data anyway.

## Where in the code

- A pass over all function bodies and static data at the start of `Emit::program` that collects the symbols of written or addressed
  globals.
- `Emit::program`: `kind` "constant " for read-only ones, which are not GC roots (static data cannot point into the heap; as roots they would
  stretch the range of data that the collector scans over the code, since constants are placed in front of it). `units.rs`, where a module gets the declaration of a symbol it uses: for a
  read-only global, its value with `available_externally`, with the alignment of the definition and without `unnamed_addr`. The text of
  the value comes from `global_init`, kept in a map by symbol, and the loop that adds declarations runs `references` on it, which it
  does not do for declarations now.
- First a count, printed with `DYIGO_TIMES`: how many globals of goopg are read-only, and how often its code loads them. The copies are
  only built if that shows enough.

## Tests

- tests/diff: tables and strings that are read in other packages, a global written only by `init`, one whose address is taken and
  written through, a slice global whose elements are written (the header is constant, the array is not), linkname aliases, a global
  written through a method with a pointer receiver; under `DYIGO_GCSTRESS=1` (constant globals with pointers are still roots).
- An IR check: a read-only global slice is `constant`, and a function in another package indexes it with `len` folded.
- The test suites, and instruction counts of goopg.

## Review

An agent reviewed the design against the code. Taken in: `Data::Slice` takes the address of the array behind a static slice, which
the first version missed and which would have made `s[i] = x` fault; the copy must come from the definition that is emitted when symbols
are shared; declarations added to a module were not scanned for the symbols they mention; constant globals should not be roots; copies
need the alignment of the definition and no `unnamed_addr`, and a smaller limit. It also noted that globals written only during
initialisation, like `var ErrX = errors.New(...)`, are the ones read most; loads of them in functions that initialisation cannot reach
could be `!invariant.load`. That needs the call graph from the `init` functions and is a possible next step.
