# Lowering to TIR

<details>
<summary>Relevant source files</summary>

- [`crates/lower/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/lower/src/lib.rs)
- [`design/02-frontend.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/02-frontend.md)

</details>

The lowering (`crates/lower`) turns checked packages — syntax trees plus
the facts the type checker recorded about them — into a TIR `Program`
(see [7 TIR: The Typed Intermediate Representation](7-TIR-The-Typed-Intermediate-Representation.md)).
It is where generics disappear: instantiation is full monomorphisation,
keyed by generic object plus interned type arguments (`design/02-frontend.md`,
decision D7), so every function and type in the output is concrete. It is
also where evaluation order is fixed: calls and other side-effecting
operations are hoisted out of expressions into statements in source order,
implicit conversions recorded by the checker are made explicit, closures
capture their variables, and package initialisation becomes ordinary
functions. The oracles named in the module doc are gc's
`cmd/compile/internal/{noder,walk,rangefunc,staticinit}`.

Input enters through one function, `lower` in `crates/lower/src/lib.rs`:
the checker, the packages in dependency order (the last is `main`, or a
library whose functions are all wanted), and the set of bodyless function
symbols code generation implements itself. Output is either a complete
`Program` or the accumulated list of errors — unsupported constructs are
reported, deduplicated, rather than panicking (`Lower::unsupported`).

## Components

- [8.1 Lowering Driver and Monomorphisation](8-Lowering-to-TIR/8.1-Lowering-Driver-and-Monomorphisation.md)
  — the `Lower` state machine, the reachability worklist, type conversion
  from checker types to interned TIR types, and `//go:` link directives.
- [8.2 Expression and Statement Lowering](8-Lowering-to-TIR/8.2-Expression-and-Statement-Lowering.md)
  — expressions, statements, assignments, control flow, closures, and
  static initialisation of globals.
- [8.3 Calls, Builtins and Constants](8-Lowering-to-TIR/8.3-Calls-Builtins-and-Constants.md)
  — call lowering (direct, indirect, method, deferred, `go`), builtin
  functions, and constant materialisation.
- [8.4 Range-over-Func Lowering](8-Lowering-to-TIR/8.4-Range-over-Func-Lowering.md)
  — `for range` over iterator functions, the yield-function protocol, and
  its interaction with `defer`/`recover`.

## Subsystem diagram

```mermaid
flowchart TD
    A["Checker facts: types, modes, constants, selections"] --> B["lower() in crates/lower/src/lib.rs"]
    C["Checked packages in dependency order"] --> B
    B --> D["types.rs: checker type to interned Ty"]
    B --> E["link.rs: go:linkname and directives"]
    B --> F["Worklist: queue of function instances"]
    F --> G["expr.rs / stmt.rs / stat.rs: bodies"]
    F --> H["call.rs / builtin.rs / konst.rs"]
    F --> I["rangefunc.rs: range-over-func"]
    D --> J["TIR Program"]
    E --> J
    G --> J
    H --> J
    I --> J
    J --> K["Inlining and escape analysis"]
```

## Data flow

1. `lower` (`crates/lower/src/lib.rs:lower`) constructs the `Lower` state
   and calls `Lower::program`. In library mode, errors about functions only
   a compiler implements are cleared afterwards.
2. `program` first indexes every function declaration by its checker
   object, numbering `init` functions within their packages and recording
   per-file language-version facts (pre-1.22 loop-variable semantics).
3. It seeds the type table's package names, numbers function-local types in
   source order (`number_types`, so their identities match gc's), collects
   link directives (`collect_links`, see
   [8.1](8-Lowering-to-TIR/8.1-Lowering-Driver-and-Monomorphisation.md)),
   and registers the runtime functions the program will need.
4. Each package gets a generated `<path>.init` function (`package_init`):
   `//go:embed` contents and variable initialisers in the checker's
   initialisation order. An initialiser that is a single global and lowers
   to static data with no preceding statements becomes the global's `Data`
   image directly; anything else becomes assignment statements.
5. A synthetic `go.start` wrapper is created as `Program::start`: it calls
   every package initialiser and `init` function in order, then
   `runtime.rtInitDone`, then `main.main` (or, in library mode, every
   non-generic function with a body is instantiated instead).
6. From there the lowering is demand-driven. Requesting a function instance
   (`func_instance`, keyed by origin object plus type arguments) creates
   the `Func` shell, records the instance, and queues the body; the main
   loop pops queued bodies (`func_body`), interface types whose method
   tables must be built (`live_type`), and newly live methods
   (`live_methods`) until nothing remains. Only reachable code is lowered.
7. `func_body` installs the instance's type-argument environment, creates
   parameter/result variables from the signature, applies directive flags
   (`noinline`, `nosplit`, `noescape`, `uintptr_escapes`, `c_frame`), and
   lowers the body statement by statement. A bodyless declaration becomes
   an `external` function; if it is neither a runtime (`rt_…`) symbol nor
   in the caller-supplied `known` set, it is reported as not implemented.

## Shared data types

The input package (`crates/lower/src/lib.rs:Package`):

```rust
/// A checked package, as input of the lowering.
pub struct Package {
    pub id: t2::PkgId,
    pub files: Vec<&'static File>,
    pub init_order: Vec<t2::Initializer>,
    /// Names and contents of the files for variables with `//go:embed`, by the position of
    /// their declaration.
    pub embeds: Vec<(Pos, Vec<(String, Vec<u8>)>)>,
}
```

Files are `'static` syntax trees; `init_order` is the checker's computed
variable-initialisation order; `embeds` carries already-read `//go:embed`
file contents keyed by declaration position.

The type-argument environment (`crates/lower/src/lib.rs:Env`):

```rust
/// Type arguments in force: type parameter handles to concrete types.
#[derive(Default)]
pub(crate) struct Env {
    /// Distinguishes environments in caches; 0 if there are no type arguments.
    key: u32,
    map: HashMap<t2::Ty, Ty>,
}
```

While a generic instance's body is lowered, `Env` maps each type parameter
(a checker type handle) to its concrete interned `Ty`. `key` is a small
integer identifying the environment in caches — 0 for the empty
environment — so type conversion results can be memoised per environment
without hashing the whole map.

The lowering state itself (`crates/lower/src/lib.rs:Lower`) holds the
checker, the `Program` under construction, the current `Env`, and the
caches that make monomorphisation terminate and deduplicate: `instances`
(object + type arguments → `FuncId`), `type_cache` and `named` for type
conversion, `globals`, `direct_methods`, plus the worklists `queue` and
`iface_queue`, the stack of function contexts `fx` (closures nest), and
the current function's variable map. Its fields are detailed in
[8.1](8-Lowering-to-TIR/8.1-Lowering-Driver-and-Monomorphisation.md).

Two aliases recur everywhere: `TE` is `dyigo_tir::Expr` (a TIR expression)
and `Tv` is `t2::TypeAndValue` (the checker's per-expression record: type,
mode, constant value). Lowering code constantly moves between the two —
reading a `Tv` via `Lower::tv`, emitting a `TE`.

## Key design decisions

- **Full monomorphisation (D7).** Each instantiation is a separate
  function/type, keyed by generic object plus interned type arguments.
  Instantiated names must match gc's format because they are visible
  through `reflect` and `%T`, and function-local types in generic code are
  distinct per instantiation (`design/02-frontend.md`).
- **Types are interned only here.** In the checker, types are handles into
  tables with structural identity; in TIR they are complete, concrete and
  free of aliases, so identity becomes index equality
  (`design/02-frontend.md`).
- **Demand-driven reachability.** Bodies are lowered only when reached
  from `go.start`, an interface method table, or reflection liveness —
  dead code costs nothing and unimplemented bodyless functions that are
  never called produce no error.
- **Symbols are stable.** `new_func` disambiguates colliding symbols with
  a `#n` suffix counted per symbol, explicitly so that a symbol does not
  depend on unrelated functions — symbols are part of object cache keys.
- **Errors, not panics, for unsupported constructs.** `unsupported`
  accumulates deduplicated `unsupported: …` errors with positions; genuine
  internal inconsistencies (a missing checker fact, a wrong number of type
  arguments) still panic, since they indicate compiler bugs.
- **gc is the oracle.** Evaluation order, closure capture rules, symbol
  naming, local-type numbering and static initialisation all cite the
  corresponding gc pass, because the runtime and reflection observe the
  results.

Sources:
- `crates/lower/src/lib.rs`
- `design/02-frontend.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
