# gc Checks Outside types2
<details>
<summary>Relevant source files</summary>

- [`crates/gccheck/src/decls.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/gccheck/src/decls.rs)
- [`crates/gccheck/src/directives.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/gccheck/src/directives.rs)
- [`crates/gccheck/src/frames.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/gccheck/src/frames.rs)
- [`crates/gccheck/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/gccheck/src/lib.rs)
- [`crates/gccheck/src/notinheap.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/gccheck/src/notinheap.rs)
- [`crates/gccheck/src/sizes.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/gccheck/src/sizes.rs)
- [`crates/gccheck/src/types.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/gccheck/src/types.rs)
- [`crates/gccheck/src/walk.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/gccheck/src/walk.rs)

</details>

The `dyigo-gccheck` crate reproduces the compile-time checks that Go's `cmd/compile` (the "oracle" in the comments) performs outside the type checker proper: `//go:` directive and linkname validation, `go:embed` placement rules, restrictions on unallocatable ("not in heap") types, anonymous-interface cycles, type-size limits, and the 1 GiB stack-frame limit. It runs over the syntax trees of one package together with the finished `Checker` state from the [type checker](5-Type-Checker-types2-Port.md), and reports plain `dyigo_syntax::Error` values; it produces no IR and mutates no program representation, so its output is purely a list of diagnostics (plus, internally, the map of valid linknames).

## Responsibilities

- Validate every `//go:` pragma syntactically and contextually, including cgo directives, wasm import/export arity, and runtime-only or standard-library-only verbs (`crates/gccheck/src/directives.rs:parse`, `crates/gccheck/src/directives.rs:directives`).
- Check directives against the declaration they are attached to: flag placement, `go:linkname`/`go:linknamestd` legality, `go:embed` variable shape, illegal flag combinations, and missing function bodies (`crates/gccheck/src/decls.rs:check`, `crates/gccheck/src/decls.rs:function`).
- Detect symbol redeclarations created by linknames (`crates/gccheck/src/decls.rs:redeclared_symbols`).
- Reject self-referential anonymous interfaces, and unallocatable types used as type arguments or inside declared map/channel types (`crates/gccheck/src/types.rs:interface_cycles`, `crates/gccheck/src/types.rs:type_arguments`, `crates/gccheck/src/types.rs:declared_types`).
- Reject unallocatable types in stack variables, parameters/results, composite literals, and `new`/`make`/`append` allocations (`crates/gccheck/src/notinheap.rs:check`).
- Enforce size limits: types larger than the address space, channel elements of 64 KiB or more, map keys/elements of 2 GiB or more (`crates/gccheck/src/sizes.rs:check`).
- Estimate stack frames, including inlined callees and call-argument areas, and reject frames of 1 GiB or more (`crates/gccheck/src/frames.rs:check`).
- Reject malformed import paths before loading (`crates/gccheck/src/lib.rs:import_error`).
- Provide the shared preorder syntax traversal, including type expressions, that most checks are written against (`crates/gccheck/src/walk.rs:files`).

## Processing flow

There are two entry phases, mirroring where the oracle stops between phases. `directives` belongs to the parser stage: its errors are reported together with type-checker errors. `check` is only for a package that type-checked without errors, and inside it the phases short-circuit in the same order the oracle would stop.

```mermaid
sequenceDiagram
    participant Caller
    participant Dir as "directives.rs:directives"
    participant Lib as "lib.rs:check"
    participant Types as "types.rs"
    participant Decls as "decls.rs:check"
    participant Sizes as "sizes.rs:check"
    participant Rest as "notinheap.rs and frames.rs"
    Caller->>Dir: directives(file, source map) per parsed file
    Dir-->>Caller: pragma syntax and placement errors
    Caller->>Lib: check(checker, files, options) after clean type check
    Lib->>Types: interface_cycles, then type_arguments, then declared_types
    alt any of the three phases reports errors
        Types-->>Caller: those errors only, later phases skipped
    else all three clean
        Lib->>Decls: validate directives against declarations, collect linknames
        Lib->>Sizes: enforce type-size limits
        alt decls or sizes reported errors
            Lib-->>Caller: combined errors, later phases skipped
        else clean
            Lib->>Rest: redeclared symbols, not-in-heap, stack frames
            Rest-->>Caller: combined errors from all three
        end
    end
```

The exact staging is in `crates/gccheck/src/lib.rs:check`: the three `types.rs` phases each run alone and return immediately on any error; then `decls::check` and `sizes::check` accumulate into one vector and short-circuit together; only then do `decls::redeclared_symbols`, `notinheap::check`, and `frames::check` run and accumulate. Most individual checks are a single `walk::files` traversal whose callback inspects each node and consults `Checker` info maps (`info.types`, `info.defs`, `info.uses`, `info.instances`) keyed by expression id or position.

## Key files

| File | Role |
| --- | --- |
| `crates/gccheck/src/lib.rs` | Crate root: `check` phase orchestration, `Options`, `import_error`, and the shared `is_not_in_heap` predicate. |
| `crates/gccheck/src/directives.rs` | Parses `//go:` pragmas into `Directive` values and `Flags` bits; exports `directives` and `embed_patterns`. |
| `crates/gccheck/src/decls.rs` | Matches directives to owning declarations; linkname, embed, flag-combination, missing-body, and redeclared-symbol checks. |
| `crates/gccheck/src/types.rs` | Post-type-checker type checks from `checkFiles`: interface cycles and unallocatable type arguments / map / channel element types. |
| `crates/gccheck/src/notinheap.rs` | Unallocatable types in variables and allocations. |
| `crates/gccheck/src/sizes.rs` | Memoized type-size computation and size-limit errors; also exports `is_generic_func` and `literal_len` for `frames.rs`. |
| `crates/gccheck/src/frames.rs` | Approximate stack-frame measurement with a simplified inlining model; 1 GiB limit. |
| `crates/gccheck/src/walk.rs` | Preorder traversal over declarations, statements, and expressions including type expressions. |

## Public API / entry points

Only four items leave the crate; everything else is `pub` within the crate or private.

```rust
// crates/gccheck/src/lib.rs:check
pub fn check(c: &mut Checker, files: &[&'static File], o: &Options) -> Vec<Error>

// crates/gccheck/src/directives.rs:directives
pub fn directives(f: &File, map: &SourceMap) -> Vec<Error>

// crates/gccheck/src/directives.rs:embed_patterns
pub fn embed_patterns(args: &str) -> Result<Vec<String>, String>

// crates/gccheck/src/lib.rs:import_error
pub fn import_error(path: &str, pkg: &str) -> Option<String>
```

`directives` needs the `SourceMap` only to decide whether a file is cgo-generated (basename starting with `_cgo_`), which gates the `go:cgo_*` verbs. `embed_patterns` is the `parseGoEmbed` port: space-separated patterns, each optionally back-quoted or double-quoted, with quoted words unquoted through the syntax scanner. `import_error` rejects importing `main`, importing the package being compiled (an import cycle), absolute paths, and non-canonical paths (compared against a local `path.Clean` port, `crates/gccheck/src/lib.rs:clean`); relative `./` and `../` paths are exempt from the canonical-form check. It answers purely from the two strings, whether or not the target package exists.

## Key data structures

The caller-facing options are deliberately minimal (`crates/gccheck/src/lib.rs:Options`):

```rust
pub struct Options<'a> {
    /// The language version of the package, e.g. "go1.27".
    pub lang: &'a str,
    /// All functions must have bodies.
    pub complete: bool,
}
```

`lang` gates version-dependent errors: `go:embed` requires go1.16 and an unresolved linkname target is only an error from go1.18 (`crates/gccheck/src/decls.rs:allows`, where an unparsable version counts as new enough). `complete` turns a bodyless, non-linknamed function into a "missing function body" error; `init` functions are checked regardless.

A parsed pragma is reduced to what declaration-level checks still need (`crates/gccheck/src/directives.rs:Directive`, with `crates/gccheck/src/directives.rs:Flags`):

```rust
/// ir.PragmaFlag; a bit for each directive that only certain declarations may have.
pub type Flags = u32;
pub const NOESCAPE: Flags = 1;
pub const NOSPLIT: Flags = 1 << 1;
pub const SYSTEMSTACK: Flags = 1 << 2;
pub const UINTPTR_KEEP_ALIVE: Flags = 1 << 3;
pub const UINTPTR_ESCAPES: Flags = 1 << 4;
pub const GO_BUILD: Flags = 1 << 5;
const NOWRITEBARRIER: Flags = 1 << 6;
/// Other directives for functions, which need no distinction.
const OTHER: Flags = 1 << 7;
pub const FUNC: Flags = !GO_BUILD;
```

```rust
/// What remains of a directive for the checks of the declaration it belongs to.
pub enum Directive {
    Flag(Flags),
    Embed,
    Linkname { verb: &'static str, local: String, remote: Option<String> },
    Nothing,
}
```

Only flags that some check distinguishes get their own bit; `go:norace`, `go:noinline`, `go:nocheckptr`, `go:cgo_unsafe_args`, and `go:registerparams` collapse into `OTHER`, and unknown verbs map to `0`, so they are silently accepted. `go:uintptrescapes` sets both `UINTPTR_ESCAPES` and `UINTPTR_KEEP_ALIVE`. `FUNC` is "everything except `go:build`", which is exactly the allowed set on a function; the package clause allows only `GO_BUILD`, and every other owner allows nothing. `Nothing` covers directives fully handled during parsing (wasm, cgo, malformed or misplaced ones). Note the scope limit in the module comment: this is the handling for packages outside the standard library on amd64, which is why `go:systemstack` and the write-barrier verbs error as runtime-only and a bare `go:uintptrkeepalive` errors as standard-library-only.

Valid linknames accumulate in a private alias (`crates/gccheck/src/lib.rs:Linknames`):

```rust
/// Symbols given by linkname directives.
type Linknames = HashMap<ObjId, String>;
```

It maps the declared function or variable object to its remote symbol name (defaulting to `<package path>.<local name>` when the directive gives no remote name). It is the hand-off between `decls::check`, which fills it, and the two later consumers: the missing-body exemption in `crates/gccheck/src/decls.rs:function` and `redeclared_symbols`.

Declaration ownership is classified per file (`crates/gccheck/src/decls.rs:Owner`):

```rust
enum Owner {
    Func,
    Var(&'static ValueSpec, bool),
    Other,
}
```

`owners` builds a map from the position the parser recorded as a pragma's owner to this classification, walking all declarations including locals; the `bool` on `Var` records whether the variable is inside a function, which `go:embed` forbids. Imports, constants, and type names are `Other`, so any flag on them is misplaced.

The traversal vocabulary (`crates/gccheck/src/walk.rs:Node`, `crates/gccheck/src/walk.rs:Visit`):

```rust
#[derive(Clone, Copy)]
pub enum Node {
    /// `true` for declarations in functions.
    Decl(&'static Decl, bool),
    Stmt(&'static Stmt),
    Expr(&'static Expr),
}

/// Returns whether the children are to be visited.
pub type Visit<'a> = &'a mut dyn FnMut(Node) -> bool;
```

The callback returns whether to descend, which checks use both for pruning (constant expressions in `sizes.rs`, interface types in `types.rs`) and for stopping a walk early (the inlining cost scan in `frames.rs`).

The size engine's state (`crates/gccheck/src/sizes.rs:Sizes`, `crates/gccheck/src/sizes.rs:Part`):

```rust
struct Sizes<'a> {
    c: &'a mut Checker,
    /// Size and alignment; `None` if they depend on type parameters.
    done: HashMap<Ty, Option<(i64, i64)>>,
    /// Types whose parts have been queued by `check`.
    checked: HashSet<Ty>,
    /// Parts of types that do not influence their size. They are computed after them,
    /// since types can refer to themselves.
    queue: Vec<(Part, Pos)>,
    errors: Vec<Error>,
    /// Where errors are reported (base.Pos).
    pos: Pos,
}

enum Part {
    Type(Ty),
    ChanElem(Ty),
    Map(Ty, Ty),
    /// All parameters and results of a function type.
    Args(Ty),
}
```

`done` memoizes each type's `(size, alignment)` once, as the oracle's `CalcSize` does; `None` means the size depends on type parameters and no limit can be judged. Parts that do not affect the enclosing type's size (pointer/slice elements, map and channel elements, signature arguments, interface methods, tuple elements) are deferred onto `queue` with the position at which their errors should be reported, because such types can refer to themselves. `pos` is the current reporting position, switched to a named type's own declaration when the type belongs to this package.

The frame estimator's state (`crates/gccheck/src/frames.rs:Frame`, `crates/gccheck/src/frames.rs:Frames`):

```rust
#[derive(Default)]
struct Frame {
    /// The largest area for arguments and results of a called function.
    callee: i64,
    /// All variables that can be on the stack.
    vars: i64,
}

struct Frames<'a> {
    c: &'a mut Checker,
    /// Functions of the package, and whether they must not be inlined.
    funcs: HashMap<ObjId, (&'static FuncDecl, bool)>,
    /// Sizes of the locals of functions that can be inlined; `None` for others.
    inlined: HashMap<ObjId, Option<i64>>,
    frame: Frame,
    /// The function being measured.
    body: &'static [Stmt],
}
```

`funcs` holds the package's non-generic functions and their `go:noinline` status; `inlined` memoizes each candidate's measured locals, with `None` meaning "not inlinable" (also inserted before measuring, so recursion is never inlined). `frame` is swapped out and restored around nested measurement of inlined bodies and function literals.

Finally, the interface-cycle search keeps a three-state memo (`crates/gccheck/src/types.rs:CycleFinder`):

```rust
struct CycleFinder<'a> {
    c: &'a mut Checker,
    cyclic: HashMap<Ty, bool>,
}
```

An interface type is inserted as `true` while its methods are being explored (so re-entering it proves a cycle) and rewritten to `false` once proven acyclic.

## Internal structure

**Directives are parsed twice.** `directives` parses each pragma with errors enabled; `crates/gccheck/src/directives.rs:parsed` re-parses the same pragmas later with errors suppressed and the cgo-file test forced true, yielding `(pos, owner, Directive)` triples for `decls.rs`. Parsing is therefore a pure function of the pragma text, and the second pass cannot re-report. A pragma not alone on its line (`!p.blank`) is "misplaced compiler directive" and becomes `Nothing`. Ownerless flag/embed directives are reported in `directives` itself; owned ones are judged in `decls::check` against the `Owner` map. Embed variable errors are reported once per variable even with several `go:embed` lines (`embeds_seen`), and `crates/gccheck/src/decls.rs:flags` folds all flag bits of one declaration for the combination checks.

**Linknames.** `crates/gccheck/src/decls.rs:linkname` requires the file to import `unsafe`, rejects remote names containing both `[` and `]` (an instantiation reference), and requires the local name to resolve in package scope to a function or variable, with duplicates rejected. A bodyless function whose object is in the linkname map is exempt from "missing function body", on the assumption the linkname target has a body. `redeclared_symbols` then computes the effective symbol of every defined top-level function (with body, no receiver, not `init`) and initialized variable — linkname if present, else `<package path>.<name>` — and reports collisions with the other declaration's position in the message.

**Not-in-heap types.** The shared predicate `crates/gccheck/src/lib.rs:is_not_in_heap` recognizes the marker named type `nih` in `internal/runtime/sys`, looking through aliases, arrays, and struct fields. `types.rs` applies it to type arguments of instantiations recorded in this package's files, and to declared map key/element and channel element types. `notinheap.rs` short-circuits unless `internal/runtime/sys` was imported at all, then checks function receivers/parameters/results, local variables, `:=` and range definitions, function-literal signatures, `&T{...}` literals, and `new`/`make`/`append` calls (unwrapping the pointer or slice result type). Blank identifiers are exempt. Call errors are positioned at the opening parenthesis, matching the oracle.

**Interface cycles.** Only anonymous interface type expressions in the syntax are entry points; the search expands embedded interfaces via the full method set and walks through pointers, slices, arrays, channels, maps, structs, tuples, and signatures, but stops at named types, which cannot be part of an anonymous cycle. After reporting one cycle, all memo entries are reset to `false` to suppress duplicates.

**Sizes.** Entry points are declared non-generic types, package variables (and their initializer expressions), and non-generic function signatures plus bodies; generic function bodies are skipped because the oracle checks each instance, and generic type declarations are skipped likewise. Inside bodies, local variable declarations, `:=`/range definitions, and every non-builtin expression type are checked, except that constant expressions prune their operands and local const/type declarations are not descended into. A slice composite literal additionally checks its implied backing array via `literal_len`, which accounts for indexed elements. `compute` uses a fixed 8-byte word: pointers, channels, maps, and signatures are one word, interfaces two, slices three. Struct layout aligns each field, adds a trailing byte when the final field is zero-sized (so its address differs from the next object), and resets an overflowing running offset to 8 after reporting, to avoid cascading errors. Named types from this package also queue their method signatures for checking, once each (`checked`).

**Frames.** This is an approximation of the oracle's post-codegen `CheckLargeStacks`, rebuilt from syntax: only temporaries that can be large are counted, sizes under 1 KiB (`LARGE`) count as zero, variables over 128 KiB (`MAX_STACK_VAR_SIZE`) are assumed heap-allocated and excluded from `vars`, and sequential statements share temporary space (statement lists take the maximum, not the sum). `stmt`/`expr` return the largest simultaneously-live temporary area, with specific models for parallel assignment (call results and all but the first possibly-panicking operand are stored), map-element assignment, type assertions in multi-value contexts, range-over-array copies, slice-literal backing arrays that provably stay on the stack (`crates/gccheck/src/frames.rs:stays`), and call arguments that may panic. Inlining is modeled with a node-count budget (`INLINE_BUDGET` 80, `CALL_COST` 57 per non-builtin call) over syntax nodes rather than IR nodes, so the decision is, per the comment, only roughly the oracle's; `go`/`defer`/`select`, local type declarations, and `recover` disqualify a function. A non-inlined call contributes its argument/result area to `frame.callee` (the maximum over calls), and the final test in `crates/gccheck/src/frames.rs:function` errors when locals or args alone reach 1 GiB, or when locals plus the callee area do; the message reports whole mebibytes of locals and args, plus callee when that is what tipped it over. Function literals everywhere in a declaration are measured as their own frames.

## Edge cases and invariants

- Phase ordering is observable behavior: errors from an earlier phase suppress all later phases, exactly as the oracle stops between phases. Callers must not run `check` on a package with type errors; the checks index `Checker` info maps assuming a successful check (for example `sizes.rs` unwraps nothing but treats missing entries as "skip", while `frames.rs` treats a missing type as `Ty::NIL` and size zero).
- All files are `&'static File`: the crate borrows the leaked syntax trees and never owns or frees them, which is what lets `walk` hand out `&'static` nodes and `Owner` hold a `&'static ValueSpec`.
- The size limits are strict inequalities in specific places: channel elements error at `>= 1 << 16`, map keys/elements at `>= 1 << 31`, struct/argument offsets at `>= MAX_WIDTH` (`1 << 50`, amd64 `MAXWIDTH`), and arrays when `len > (MAX_WIDTH - 1) / size`. Arithmetic is saturating throughout, so overflow degrades to a limit error rather than wrapping.
- Sizes depending on type parameters yield `None` and are silently accepted; a struct with any unknown field size has unknown size, though known fields still get their offsets checked.
- The frame check is knowingly approximate: generic functions are excluded entirely, inlining cost is counted on syntax nodes, escape behavior is approximated by `stays` (where the oracle's escape analysis would keep more on the stack, the function is accepted), and sub-1 KiB sizes are ignored. It can therefore both miss and, in principle, over-report relative to the oracle, but only near the 1 GiB boundary does the approximation matter.
- Directive handling assumes non-standard-library packages on amd64: runtime-only and stdlib-only verbs are errors, wasm directives are arity-checked but otherwise ignored, and `go:cgo_import_dynamic` is permitted in ordinary files (for packages such as `golang.org/x/sys/unix`) provided the library name passes `safe_arg`, while other `go:cgo_*` verbs require a `_cgo_`-prefixed file.
- Unknown `//go:` verbs are not errors; they parse to `Flag(0)` and pass placement checks anywhere.
- `import_error` is purely lexical: it does not check that the package exists, and local relative paths skip canonicalization entirely, so `./x//y` is accepted while `unicode//utf8` is not.

Sources:

- `crates/gccheck/src/decls.rs`
- `crates/gccheck/src/directives.rs`
- `crates/gccheck/src/frames.rs`
- `crates/gccheck/src/lib.rs`
- `crates/gccheck/src/notinheap.rs`
- `crates/gccheck/src/sizes.rs`
- `crates/gccheck/src/types.rs`
- `crates/gccheck/src/walk.rs`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
