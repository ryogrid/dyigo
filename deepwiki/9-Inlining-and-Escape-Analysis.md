# Inlining and Escape Analysis

<details>
<summary>Relevant source files</summary>

- [`crates/inline/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/inline/src/lib.rs)
- [`crates/escape/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/escape/src/lib.rs)
- [`design/03-codegen.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/03-codegen.md)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/driver/src/main.rs)
- [`crates/tir/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/tir/src/lib.rs)

</details>

Between lowering ([8 Lowering to TIR](8-Lowering-to-TIR.md)) and LLVM code generation ([10 LLVM Code Generation](10-LLVM-Code-Generation.md)), the driver runs three passes over the whole-program TIR: devirtualisation and inlining in `crates/inline`, then escape analysis in `crates/escape`. Their shared purpose is deciding what can live on the stack. Inlining runs first because many allocations are only recognisably local once the constructor, iterator, or closure-returning function that made them has been expanded into its caller; escape analysis then decides, for every variable and every allocating expression, whether stack storage is sound, and records the answer in TIR for the emitter. Both passes are ports of the corresponding gc passes — `cmd/compile/internal/inline/inl.go` plus `devirtualize/devirtualize.go`, and `cmd/compile/internal/escape` — and both can dump their decisions in gc's format for comparison (`dyigo inline`, `dyigo escape`).

## Components

- [9.1 Inlining and Devirtualisation](9-Inlining-and-Escape-Analysis/9.1-Inlining-and-Devirtualisation.md) — `crates/inline`: turns interface-method calls into direct calls where the dynamic type is known (`devirt.rs`), expands calls of small functions under a cost budget, and marks functions nothing refers to any more.
- [9.2 Escape Analysis](9-Inlining-and-Escape-Analysis/9.2-Escape-Analysis.md) — `crates/escape`: a location-graph analysis that sets `Var::heap`, the `Storage` of every allocation, and `Program::collecting`.

## Subsystem diagram

```mermaid
flowchart TD
    LOWER["crates/lower<br/>dyigo_lower::lower"] -->|"Program (TIR)"| DEVIRT["crates/inline/src/devirt.rs<br/>direct_calls"]
    DEVIRT --> INLINE["crates/inline/src/lib.rs<br/>inline()"]
    PGO["crates/pgo profile<br/>(optional Hints)"] --> INLINE
    INLINE -->|"Program, bodies expanded,<br/>Func::unused marked"| ESCAPE["crates/escape/src/lib.rs<br/>analyze()"]
    ESCAPE -->|"Var::heap, Storage,<br/>Program::collecting"| EMIT["crates/emit<br/>dyigo_emit::emit"]
    DRIVER["crates/driver/src/main.rs<br/>front_end()"] -.->|"orders the passes,<br/>-O0 / log modes"| INLINE
    DRIVER -.-> ESCAPE
```

## Data flow

The sequencing lives in `front_end` in `crates/driver/src/main.rs`, immediately after `dyigo_lower::lower` returns the `Program` and the front-end data (checker and syntax trees) has been freed:

1. If optimisation is on (`o.opt != OptLevel::None`) and the driver is not in escape-logging mode, it calls `dyigo_inline::inline(&mut p, &known, hints)`. `known` is the set of function symbols code generation implements itself (intrinsics), whose calls cost nothing to inline; `hints` carries an optional PGO profile that raises the budget for hot calls. There is no inlining at `-O0`, and none when printing escape decisions, so that `dyigo escape` output is comparable with `go build -gcflags='-m -l'`. In `dyigo inline` mode the returned list of inlinable functions and costs is printed and the driver exits.
2. Inside `inline` (`crates/inline/src/lib.rs:inline`), `devirt::direct_calls` runs first, rewriting interface-method calls to direct calls where the set of possible dynamic types is known and small. Then functions are processed bottom-up over the strongly connected components of the call/reference graph: each function's calls are expanded where the callee's cost fits the budget, and afterwards the function's own inlinability and cost are computed for its callers. Finally `find_unused` marks functions that nothing refers to, so they are not compiled.
3. The driver then calls `dyigo_escape::analyze(&mut p, log)`. With a log vector (the `dyigo escape` command) it records every decision as a `Decision { pos, what }` for printing against source positions; in a normal build it passes `None`.
4. Inside `analyze` (`crates/escape/src/lib.rs:analyze`), `Program::collecting` is computed first — the functions that can reach `runtime.GC` by static calls — and then functions are analysed bottom-up, mutually recursive ones together, in an order that also tries to place interface-method targets before their callers. Each function's effect on its parameters is summarised in a `Leaks` summary that callers consume.
5. The annotated `Program` goes to `dyigo_emit::emit`, which reads `Var::heap` and each allocation's `Storage` to choose between a stack alloca and a heap allocation, and `Program::collecting` to keep stack slots clear of dead pointers around GC calls.

## Shared data types

The vocabulary is TIR itself ([7 TIR: The Typed Intermediate Representation](7-TIR-The-Typed-Intermediate-Representation.md)). The fields these passes read and write:

```rust
#[derive(Clone, Debug)]
pub struct Var {
    pub name: String,
    pub ty: Ty,
    /// The function that declares it. Other functions refer to it by capture.
    pub owner: FuncId,
    pub addr_taken: bool,
    pub captured: bool,
    /// Assigned other than by its declaration.
    pub reassigned: bool,
    /// Assigned after the first closure captured it, or large: closures need its address.
    pub changed: bool,
    /// Outlives its scope. Set by the escape analysis, only if `by_ref`.
    pub heap: bool,
}
```

`crates/tir/src/lib.rs:Var`. The lowering sets `addr_taken`/`captured`/`changed`, which together decide `by_ref()` — whether closures capture the variable's address rather than its value. Escape analysis sets `heap`, and only for `by_ref` variables: a variable captured by value or never addressed has no identity that could outlive its frame.

```rust
/// Where the memory comes from that an expression or statement allocates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Storage {
    #[default]
    Heap,
    /// The frame of the function. An operation in a loop gets the same memory each time.
    Stack,
    /// The operand of a conversion between string and bytes: nothing modifies the result, or
    /// nothing keeps it.
    Shared,
    /// During the escape analysis: the number of the allocation in its function.
    Site(u32),
}
```

`crates/tir/src/lib.rs:Storage`. Every allocating expression and statement carries a `Storage`; lowering leaves the default `Heap`, escape analysis rewrites it to `Stack` or `Shared` where sound, using `Site(n)` as a temporary numbering of allocation sites within a function while it works.

```rust
/// A profile of the program, and what finds the line of a position.
#[derive(Clone, Copy)]
pub struct Hints<'a> {
    pub profile: &'a dyigo_pgo::Profile,
    pub line: &'a dyn Fn(u32) -> i64,
}
```

`crates/inline/src/lib.rs:Hints`. The optional PGO input to inlining: the profile says which functions were called at which source lines and with what weight, and `line` maps a TIR position to a source line so call sites can be matched against it. Hot calls get a much larger cost budget.

```rust
/// A decision, for comparison with those that gc prints with -m.
pub struct Decision {
    pub pos: u32,
    pub what: String,
}
```

`crates/escape/src/lib.rs:Decision`. One escape-analysis decision at a source position, produced only in logging mode; `tools/compare-escape.py` diffs the full list against gc's `-m` output.

`Program::collecting` (`crates/tir/src/lib.rs:Program`) is the third output of the subsystem: the set of functions that call `runtime.GC`. Because the collector scans stacks completely, a dead pointer left in a stack slot of such a function would keep its object alive, so the emitter keeps nothing but plain variables on those frames and clears temporaries before the call.

## Key design decisions

- **Inline before escape, LLVM inlines the rest.** TIR-level inlining exists to expose allocations to escape analysis, not to do all inlining: the budget is `MAX_COST = 200` (more than twice gc's 80, per the comment in `crates/inline/src/lib.rs`, trading compile time for stack allocation), and LLVM's own inliner handles what remains. An inlined body keeps its identity in `Stmt::Inlined` so tracebacks and `runtime.Callers` are unchanged.
- **Whole program, but library-stable summaries.** The compiler always sees the whole program, so there is no export data; yet escape summaries (`Leaks`) are computed bottom-up over strongly connected components and depend only on the function and what it refers to, so a library function's generated code is identical in every program containing it — a requirement of the object cache.
- **gc's sizes and costs, as far as TIR permits.** Escape size limits match gc (128 KiB variables, 64 KiB implicit allocations, 1 KiB interface values), and inline costs follow `inl.go`, so decisions can be diffed against gc directly. Known accepted differences are documented in `design/03-codegen.md`: dyigo knows more where generics are monomorphic, and map contents are always heap.
- **Devirtualisation is part of inlining.** Turning an interface call into a direct call is what makes the callee inlinable and its parameter summary usable, so `devirt::direct_calls` runs as the first step of `inline`, using the same live-type set (`Program::targets`) that decides which methods are compiled at all.

Sources:
- `crates/inline/src/lib.rs`
- `crates/escape/src/lib.rs`
- `design/03-codegen.md`
- `crates/driver/src/main.rs`
- `crates/tir/src/lib.rs`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
