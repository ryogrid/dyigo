# TIR: The Typed Intermediate Representation
<details>
<summary>Relevant source files</summary>

- [`crates/tir/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/tir/src/lib.rs)
- [`design/01-architecture.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/01-architecture.md)

</details>

TIR is the whole-program, monomorphic intermediate representation between the type checker and LLVM code generation (`crates/tir/src/lib.rs`, `design/01-architecture.md`). [Lowering](8-Lowering-to-TIR.md) turns checked syntax into a `Program` in which every type is concrete and interned, implicit conversions are explicit, and evaluation order is already fixed: calls and everything else with side effects are statements, while expressions only read memory, allocate, or panic. [Inlining and escape analysis](9-Inlining-and-Escape-Analysis.md) then rewrite that same `Program` in place — inlining bodies, devirtualizing calls, and deciding stack versus heap storage — before [LLVM code generation](10-LLVM-Code-Generation.md) consumes it. The `crates/tir` crate itself contains no passes; it is the shared vocabulary (types, program structure, traversal, call-graph components) that the producing and consuming crates agree on.

## Components

- [7.1 TIR Types and Interning](7-TIR-The-Typed-Intermediate-Representation/7.1-TIR-Types-and-Interning.md) — the concrete, interned type system (`crates/tir/src/types.rs`, re-exported as `Basic`, `Field`, `Kind`, `MethodDecl`, `Named`, `Sig`, `Ty`, `Types`).
- [7.2 TIR Structure, Visiting and SCCs](7-TIR-The-Typed-Intermediate-Representation/7.2-TIR-Structure-Visiting-and-SCCs.md) — functions, statements, expressions and globals in `crates/tir/src/lib.rs`, plus traversal (`crates/tir/src/visit.rs`: `walk`, `walk_mut`) and call-graph strongly connected components (`crates/tir/src/scc.rs`: `callees`, `components`).

## Subsystem diagram

```mermaid
flowchart TD
    Syntax["crates/syntax AST with positions"] --> Types2["crates/types2 checker facts"]
    Types2 --> Lower["crates/lower monomorphisation and order"]
    Lower --> Program["crates/tir/src/lib.rs Program"]
    Types["crates/tir/src/types.rs interned Types"] --> Program
    Visit["crates/tir/src/visit.rs walk and walk_mut"] --> Inline["crates/inline inlining and devirtualisation"]
    SCC["crates/tir/src/scc.rs callees and components"] --> Escape["crates/escape stack or heap"]
    Program --> Inline
    Inline --> Escape
    Escape --> Emit["crates/emit textual LLVM IR"]
    Emit --> LLVM["crates/llvm parse, verify, optimise, emit object"]
```

## Data flow

1. The checker records types, objects, and facts over the syntax tree; [gc checks](6-gc-Checks-Outside-types2.md) contribute errors only and no program data (`design/01-architecture.md` pipeline).
2. Lowering monomorphizes generic code, hoists calls out of expressions into temporaries in source order (as gc's `order` pass does), makes implicit conversions explicit, and builds one `Program`: all functions, all local variables, all globals with static initial data, and the interned `Types` table (`crates/tir/src/lib.rs:Program`).
3. Lowering also fills the program-level indexes code generation needs: `start` (initializes all packages and calls `main.main`), `hooks` and `called` (functions the runtime or C code reach by symbol), interface `methods` and possible call `targets`, and `collecting` (functions that statically call `runtime.GC`).
4. Inlining and devirtualization rewrite function bodies in place, using `walk`/`walk_mut` traversal; an inlined body appears as a `Stmt::Inlined` node and fully-inlined functions are marked `unused` rather than removed (`crates/tir/src/lib.rs:Func`).
5. Escape analysis, ordered by call-graph SCCs from `components`, annotates allocations with their final `Storage` and sets `Var::heap` for by-reference variables that outlive their scope.
6. Emit walks the finished `Program` and produces one LLVM module per package; constant composite literals already sit in globals as `Data`, so they become LLVM globals instead of startup code (`design/01-architecture.md`, static initialisation).

## Shared data types

Everything is referenced by small integer ids into `Program` vectors, never by pointer (`crates/tir/src/lib.rs:VarId` and siblings):

```rust
pub type VarId = u32;
pub type FuncId = u32;
pub type GlobalId = u32;
/// Loops, switches and labels that branches refer to; unique in the program.
pub type LabelId = u32;
```

The root value passed between lowering, the TIR passes, and emit (`crates/tir/src/lib.rs:Program`):

```rust
#[derive(Default)]
pub struct Program {
    /// Go functions that the runtime calls, in the order it expects them.
    pub hooks: Vec<FuncId>,
    /// Functions that generated code or C code calls by their symbols.
    pub called: Vec<FuncId>,
    pub types: Types,
    /// Local variables of all functions.
    pub vars: Vec<Var>,
    pub funcs: Vec<Func>,
    pub globals: Vec<Global>,
    /// Initialises all packages and calls main.main.
    pub start: FuncId,
    /// Method sets of the types whose values can be in interfaces, in the order
    /// of `types::method_order`.
    pub methods: dyigo_syntax::hash::HashMap<Ty, Vec<IfaceMethod>>,
    /// For an unnamed interface type and the index of a method: the functions that calls can reach, as
    /// `IfaceMethod::func`, if all are known.
    pub targets: dyigo_syntax::hash::HashMap<(Ty, usize), Vec<FuncId>>,
    /// The functions that call runtime.GC, by static calls; see `liveness.rs` in crates/emit.
    /// Nothing of theirs is on the stack except plain variables.
    pub collecting: dyigo_syntax::hash::HashSet<FuncId>,
}
```

`vars` is program-wide, not per-function: a `Func` lists its parameter, result, and capture `VarId`s, and each `Var` names its owning function. `methods` and `targets` precompute interface dispatch facts so emit and devirtualization do not rediscover them; `collecting` is a liveness constraint handed to emit. Because ids are indices, passes can add variables and functions by appending, and stale references stay detectable rather than dangling.

A variable carries the facts the closure and escape machinery need (`crates/tir/src/lib.rs:Var`):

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

The invariant tying the flags together is `Var::by_ref`: a variable is captured by address exactly when its address is taken, or when it is captured and `changed`; only then can escape analysis set `heap`. A `Func` (detailed in [7.2](7-TIR-The-Typed-Intermediate-Representation/7.2-TIR-Structure-Visiting-and-SCCs.md)) holds symbol and traceback name, package, positions, parameter/result/capture ids, a `Vec<Stmt>` body, optional defer-frame and recover-token variables, and directive-derived flags such as `noinline`, `nosplit`, `noescape`, and `c_frame`.

Expressions are typed nodes with an allocation annotation (`crates/tir/src/lib.rs:Expr`, `crates/tir/src/lib.rs:Storage`):

```rust
#[derive(Clone, Debug)]
pub struct Expr {
    pub ty: Ty,
    /// Where a panic happens; 0 for that of the expression or statement around it.
    pub pos: u32,
    /// For expressions that allocate: Closure, Concat, Convert, ToIface, New, SliceLit.
    pub mem: Storage,
    pub kind: ExprKind,
}
```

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

`ty` is always present and concrete, so consumers never re-derive types; `pos` is 0 unless this subexpression is where a panic is attributed. `mem` defaults to `Heap` and is meaningful only on allocating expressions and statements (calls to `make`-like operations, `append`, `defer`); escape analysis temporarily rewrites it to `Site(n)` to number allocations within a function, then settles it to `Stack`, `Heap`, or `Shared`. Statements (`Stmt`) cover control flow, calls with a `Callee` and a `Link` escape summary, channel and map operations, `defer`/`go`/`recover`, and runtime helpers such as map iteration and rune decoding; globals pair a symbol and type with static `Data` (zero, scalars, strings, addresses, aggregates, interface values) or a `foreign` marker for C-defined symbols.

## Key design decisions

- **Monomorphic and interned.** Generic instantiations are materialized by lowering and every type is a concrete `Ty` handle into `Program::types`; there are no type parameters, aliases to resolve, or implicit conversions left for later passes (`design/01-architecture.md`).
- **Side effects live in statements.** Expressions only read memory, allocate, or panic, and lowering hoists calls into temporaries in source order, so evaluation order is fixed before inlining, escape analysis, or LLVM see the program. Short-circuit `AndAnd`/`OrOr` expressions are the exception that proves the rule: their right side needs no statements.
- **Whole program, index-based.** One `Program` holds every function, variable, and global of the build (the driver compiles the whole program in one process until the object cache exists); `u32` ids keep the graph cloneable, walkable, and cheap to rewrite, at the cost of passes having to maintain the side indexes (`methods`, `targets`, `collecting`) themselves.
- **Facts are fields, not recomputed.** Directive flags, capture behavior, interface method sets, possible dispatch targets, and GC-collecting functions are recorded on `Func`, `Var`, and `Program` during lowering, because the syntax and checker state that produced them are gone by emit time.
- **Static data is a separate language.** `Data` mirrors constant `Expr` values (via `Expr::data`) so constant composite literals become globals instead of initialization code; missing aggregate parts are zero in both representations.
- **The crate is definitions only.** `crates/tir` exports types, structure, `walk`/`walk_mut`, and `callees`/`components`, and depends on no compiler pass; the compiler crates likewise never depend on the runtime crate, sharing only a few tested facts such as runtime signatures and descriptor layouts (`design/01-architecture.md`).

Sources:

- `crates/tir/src/lib.rs`
- `design/01-architecture.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
