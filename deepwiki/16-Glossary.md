# Glossary

<details>
<summary>Relevant source files</summary>

- [`README.md`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/README.md)
- [`crates/tir/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/tir/src/lib.rs)
- [`crates/escape/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/escape/src/lib.rs)
- [`crates/emit/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/lib.rs)
- [`crates/rt/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/lib.rs)
- [`crates/tir/src/callers.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/tir/src/callers.rs)
- [`crates/emit/src/nonnil.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/nonnil.rs)
- [`crates/rt/src/cpuprof.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/cpuprof.rs)

</details>

dyigo is a Go 1.27.4 compiler written in Rust that generates code through LLVM and links against a Rust port of the Go scheduler (`crates/rt`). Its source code and design notes use a small, fairly idiosyncratic vocabulary: "the oracle", "big" values, "variants", "hooks", "roots", "level", "collecting" functions, `Storage::Caller`, and so on. This page defines those terms, says which crate or type each one belongs to, and shows where in the pipeline each one appears. The definitions come from the doc comments and code of the TIR crate (`crates/tir/src/lib.rs`), the escape analysis (`crates/escape/src/lib.rs`), the LLVM IR emitter (`crates/emit/src/lib.rs`), the runtime entry (`crates/rt/src/lib.rs`) and the project `README.md`. For full treatment, follow the links to the section pages, starting with [1 Overview](1-Overview.md).

## Responsibilities

- Define the vocabulary shared across crates: TIR identifiers (`VarId`, `FuncId`, `GlobalId`, `LabelId`), allocation storage classes (`Storage`), call-link knowledge (`Link`), and runtime handshake structures (`rt::Program`, `Hooks`, `Root`).
- Explain project jargon that appears in comments without definition: *oracle*, *big*, *huge*, *by_ref*, *variant*, *collecting*, *level / ZEN3*, *ABI0*, *open defers*, *checkpoint*, *read-only globals*.
- Pin down the numeric thresholds that many terms depend on (`MAX_VARIABLE`, `MAX_FIRST`, `MAX_VAR`, `MAX_IMPLICIT`, `MAX_IFACE`, `WHOLE`, `MAX_COPY`, `ROOM`, the 4-register "big" cutoff, the 1 MiB "huge" cutoff).
- Show where in the compile and run pipeline each term first appears.

## Processing flow

The diagram places the glossary terms on the path from a Go source file to a running program. Each node is a real crate or function. The terms shown on edges are defined below.

```mermaid
flowchart TD
    SRC["Go source + overlay/"] --> SYN["crates/syntax: parse"]
    SYN --> TC["crates/types2: type check"]
    TC --> LOW["crates/lower: build TIR Program"]
    LOW -->|"Program.hooks, start, methods, targets"| TIR["dyigo_tir::Program"]
    TIR --> INL["crates/inline: inlining on TIR"]
    INL --> ESC["dyigo_escape::analyze"]
    ESC -->|"sets Var.heap, Storage, collecting"| EMIT["dyigo_emit::emit"]
    EMIT -->|"Emit::program: globals, roots, itabs"| GP["@go.program constant"]
    EMIT -->|"Emit::func per Func"| IR["textual LLVM IR Modules"]
    IR --> LLVM["crates/llvm: O3 + link"]
    GP --> MAIN["C main calls rt_start"]
    LLVM --> MAIN
    MAIN --> RTS["rt_start: level check, gc::init, stack::init, signal::init"]
    RTS --> RUN["proc::run_main calls Hooks.main with start"]
```

The README lists inlining and escape analysis as TIR-level optimizations but does not state the order between them. The diagram's order is an assumption that the driver page should confirm. What is certain is that `dyigo_escape::analyze` writes `Var::heap`, every `Storage` and `Program::collecting` before emission. The last three nodes come straight from `crates/emit/src/lib.rs:Emit::program`, which emits `define i32 @main(...)` calling `@rt_start(ptr @go.program, ...)`, and from `crates/rt/src/lib.rs:rt_start`.

## Key files

| file | role |
|---|---|
| `crates/tir/src/lib.rs:Program` | Whole-program TIR: functions, variables, globals, method sets, call targets, runtime hooks |
| `crates/tir/src/lib.rs:Storage` | Where an allocation's memory comes from (heap, frame, caller, shared, escape site) |
| `crates/tir/src/lib.rs:Stmt` / `ExprKind` | Statement and expression vocabulary of TIR |
| `crates/escape/src/lib.rs:analyze` | Escape analysis entry. Bottom-up over call-graph components, compared against gc's `-m` |
| `crates/emit/src/lib.rs:emit` | Generates the LLVM modules of a whole program, including C `main` |
| `crates/emit/src/lib.rs:Emit::big` | Defines a "big" type, which is passed by address |
| `crates/rt/src/lib.rs:Program` | `#[repr(C)]` mirror of `@go.program`, which the compiler hands to the runtime |
| `crates/rt/src/lib.rs:rt_start` | Process entry point of compiled programs |
| `README.md` | Project-level terms: oracle toolchain, goopg, x86-64-v3 default, `tests/diff`, ABI0 wrappers |

## Public API / entry points

The signatures below are where the glossary terms cross crate boundaries.

```rust
// crates/escape/src/lib.rs
pub fn analyze(p: &mut Program, log: Option<&mut Vec<Decision>>)

// crates/emit/src/lib.rs
pub fn emit(p: Program, map: Rc<RefCell<SourceMap>>, level: u8, profile: Option<Profile>) -> Modules
pub fn set_optimize(on: bool)

// crates/tir/src/callers.rs
pub fn known_callers(p: &Program) -> Vec<bool>
pub fn constant_args(p: &Program, known: &[bool]) -> Vec<Vec<Option<Expr>>>

// crates/rt/src/lib.rs
#[no_mangle]
pub unsafe extern "C" fn rt_start(p: *const Program, argc: i32, argv: *const *const u8) -> !
pub fn program() -> &'static Program
pub fn crashing() -> bool
pub unsafe fn runtime_error(msg: &str) -> !
pub unsafe fn plain_error(msg: &str) -> !
pub fn first_fatal()
```

## Key data structures

### `dyigo_tir::Program`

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
    /// Globals that assembly uses: assembly may write them (design/goasm/04).
    pub asm_globals: Vec<GlobalId>,
    /// The contents of `go_asm.h` for each package with assembly, by the path given to the assembler (design/goasm/04).
    pub asm_headers: Vec<(String, String)>,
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
Cited as `crates/tir/src/lib.rs:Program`.

- `vars`, `funcs` and `globals` are flat arenas. `VarId`, `FuncId` and `GlobalId` (all `u32`) index them, so ids are global to the whole program, not local to a function.
- `hooks` lists the Go functions that `crates/rt` calls. Their order must match `rt::Hooks` field for field, because `Emit::program` writes them as a `[h x ptr]` array at the end of `@go.program`.
- `start` is the function that initializes every package and calls `main.main`. It becomes the first field of `rt::Program` as a static closure.
- `targets` enables devirtualization. When every function that an interface method call can reach is known, they are listed here. The escape analysis also uses it to order components (`crates/escape/src/lib.rs:order`).
- `collecting` is filled by `crates/escape/src/lib.rs:collecting`: everything that reaches `runtime.GC` by static calls, excluding package `reflect`.

### `Var` and `by_ref`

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

impl Var {
    /// Is the variable more than its value, so that closures capture its address?
    pub fn by_ref(&self) -> bool {
        self.addr_taken || (self.captured && self.changed)
    }
}
```
Cited as `crates/tir/src/lib.rs:Var`.

The invariant is that `heap` implies `by_ref()`. `analyze` only adds variables to its heap list when `g.has(l, ESCAPES) && by_ref()`. `Emit::loc` asserts that `owner` is the function being emitted, because other functions must reach the variable through `Func::captures`.

### `Storage`

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Storage {
    #[default]
    Heap,
    /// The frame of the function. An operation in a loop gets the same memory each time.
    Stack,
    /// At this offset in memory of the caller, whose address is the first parameter (variants of functions, see
    /// crates/escape/src/variant.rs).
    Caller(u64),
    /// The operand of a conversion between string and bytes: nothing modifies the result, or
    /// nothing keeps it.
    Shared,
    /// During the escape analysis: the number of the allocation in its function.
    Site(u32),
}
```
Cited as `crates/tir/src/lib.rs:Storage`.

`Site(n)` exists only while the escape analysis runs. `number` assigns the sites and `Analysis::decide` replaces each one with `Heap`, `Shared`, `Caller(off)` or `Stack`. Code generation never expects to see `Site`.

### `Link`

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// Its body, or the directives of the external function.
    #[default]
    Known,
    /// Called through a declaration without body, whose directives count. Oracle: paramTag in
    /// cmd/compile/internal/escape.
    Escapes,
    NoEscape,
}
```
Cited as `crates/tir/src/lib.rs:Link`. Each `Stmt::Call` carries one. It records what the escape analysis may assume about how a static callee uses its arguments.

### Runtime handshake: `rt::Program` and `Root`

```rust
#[repr(C)]
pub struct Program {
    /// Func value that initialises all packages and calls main.main.
    pub start: *const Code,
    pub roots: *const Root,
    pub nroots: usize,
    pub itabs: *const u8,
    pub nitabs: usize,
    pub typelinks: *const u8,
    pub ntypelinks: usize,
    /// The processor that the code needs, see level.rs.
    pub level: usize,
    pub hooks: Hooks,
}

#[repr(C)]
pub struct Root {
    pub ptr: *const u8,
    pub size: usize,
    pub n: usize,
    /// Which words of each of the n elements contain pointers.
    pub mask: *const u8,
}
```
Cited as `crates/rt/src/lib.rs:Program` and `crates/rt/src/lib.rs:Root`.

The layout must match the LLVM type that `Emit::program` writes for `@go.program`: `{ptr, ptr, i64, ptr, i64, ptr, i64, i64, [h x ptr]}`. Each `Root` is written as `{ptr, i64, i64, ptr}` by `Emit::root`. `Code` is `*const u8`. Every Go function receives its closure context in `r10` (the LLVM `nest` parameter), and functions without captures ignore it.

## Glossary of terms

### Project and process terms

| Term | Meaning | Where |
|---|---|---|
| **oracle** | The official Go 1.27.4 toolchain (`reference/go`), which is the reference for all behaviour. Comments write `Oracle: cmd/compile/...` to name the gc code a piece of logic mirrors. `tools/build-oracle.sh` builds it. | `README.md`, `crates/escape/src/lib.rs` |
| **gc** | The official Go compiler (`cmd/compile`). dyigo copies its cost models and limits, and compares escape decisions with gc's `-m` output (`Decision`). | `crates/escape/src/lib.rs:Decision` |
| **overlay** | `overlay/`: small adaptations of the standard library sources. `overlay/runtime` holds the Go side of the runtime, including the hook functions. | `README.md`, `crates/rt/src/lib.rs` |
| **goopg** | A PostgreSQL clone written in Go. It is the first large benchmark program (TPC-H and `pgbench -S`). | `README.md` |
| **differential tests** | `tests/diff`: compares program output against go1.27.4 (gc). `tools/record-diff.sh` records the expected results. | `README.md`, `tools/` |
| **ratchet** | `dyigo-testdir --ratchet tests/expected-pass.txt`: the list of official tests that must keep passing. See [15 Official Test Runner (dyigo-testdir)](15-Official-Test-Runner-dyigo-testdir.md). | `README.md` |
| **design/** | Design documents of the optimizations (for example `design/o2/02-runtime-calls.md`, `design/o3/02`, `design/goasm/03`, `design/o5/05`, `design/llvm-hints/03`). Many comments cite these documents. | `README.md`, all crates |

### TIR terms ([8 Typed Intermediate Representation (TIR)](8-Typed-Intermediate-Representation-TIR.md))

| Term | Meaning |
|---|---|
| **TIR** | Typed intermediate representation. It is monomorphic, all types are interned (`Ty`), and calls are statements. Expressions only read memory, allocate or panic. The lowering hoists calls out of expressions in source order. |
| **place** | An expression with an address: `Var`, `Global`, `Deref`, `Index`, or a `Field` of a place (`Expr::is_place`). |
| **`Stmt::At`** | Sets the source position of the statements that follow. `Expr::pos == 0` means "that of the enclosing expression or statement". |
| **`Stmt::Inlined`** | The body of a function inlined at the current position, kept with its `FuncId`. The emitter records inlined functions (`FuncState::inlines`, `Emit::inlined`) for the positions of the instructions. |
| **`Func::unused`** | The function was inlined everywhere, so `Emit::program` skips it. |
| **wrapper** | Compiler-made function (`Func::wrapper`) that tracebacks omit. `wrapper_of` points to the method that a method wrapper forwards to. |
| **frame / token** | `Func::frame` holds the pointer to the defer frame, and `Func::token` the recover-handshake token. |
| **range-over-func** | Loops over iterator functions. Their bodies may contain `defer` (which counts toward `frame`), and calling the body in the wrong state panics (`Stmt::PanicRangeState`). |
| **`Callee::Known`** | A func-value call proved to have one target. `Analysis::decide` rewrites `Callee::Value` into it when `callees` finds exactly one function. |
| **`Data`** | Static initializer of a global: scalars, `Addr`/`Part` of other globals, `Func`, `Slice`, `Aggregate` (missing parts are zero), `Iface`. |
| **`IfaceMethod::func` / `direct`** | The method entry that takes the interface data word as receiver, and the one that takes the receiver itself (present only if reflection can ask for it). |
| **`c_frame`** | `//go:cgo_unsafe_args`: parameters and results form one C struct, and the function passes the address of the first one. |
| **`nosplit`** | Runtime function that is no preemption point and does not check the stack. Emitted with `"gc-leaf-function"`. |
| **`Stmt::Forward`** | In a `wrapper` that stands between a deferred call and a method it calls: passes the right to recover on to the callee, which is not static (design/o4/08-compatibility.md). |
| **known callers** | A function called only by static calls (`Callee::Static`) visible in TIR: not a hook, not in `called`, not `start`, not a method entry (`callers::known_callers`). `callers::constant_args` finds the literal that all of them pass for a parameter (design/o5/05). |

### Escape analysis terms ([10 TIR Optimizations](10-TIR-Optimizations.md))

| Term | Meaning |
|---|---|
| **component / batch** | Mutually recursive functions, analysed together bottom-up (`components`, `order`, `Analysis::batch`). Batches larger than 32 are first solved together without following stores, then by groups of the same outermost function. |
| **Leaks** | Per-parameter summary of where a parameter flows. It depends only on the function and its callees, so library code is identical in all programs. External functions get `HEAP`, or `MUTATOR`+`CALLEE` with `//go:noescape`. |
| **site** | A numbered allocation in a function (`Storage::Site`). `number` assigns site numbers to `Closure`, `Concat`, `Convert`, `ToIface`, `New`, `SliceLit` and to every statement with a `mem` field. |
| **shared** | `Storage::Shared`. A `string(b)` or `[]byte(s)` operand that may use the other value's memory because nothing modifies or keeps it (`share`). |
| **variant** | A copy of a function that places objects it returns into memory owned by the caller (`Storage::Caller(off)`). See `variant::redirect` and `variant::drop_unused`. |
| **grown** | The heap array that an append makes when the first array is full. It may hold frame addresses if nothing outlives them. |
| **stores through pointers** | dyigo follows stores through pointers (`Analysis::stores`, `track`). gc sends them to the heap. |
| **collecting** | Functions that statically reach `runtime.GC`. Their address-taken variables and their allocation sites are forced to the heap. |

### Code generation terms ([11 Code Generation (emit)](11-Code-Generation-emit.md))

| Term | Meaning |
|---|---|
| **big** | A struct or array that needs more than 4 registers (`Emit::big`, `registers`: slice = 3, string/interface/complex = 2). It is passed as `ptr noalias nocapture readonly` and represented by a pointer to memory that is never modified. |
| **by_address** | A big type larger than 1024 bytes. Functions return the address of a heap copy instead. |
| **huge** | Larger than 1 MiB (`Emit::huge`). Never in a frame. Variables get `Loc::Boxed` and temporaries become heap objects. |
| **packed** | Small struct whose fields share words, passed one register per word (`Emit::packed`). |
| **Loc::Stack / Loc::Boxed** | A variable's alloca, or an alloca that holds a pointer to the variable (when it is on the heap or huge). Either is marked volatile when recovery after a panic reads it. |
| **roots** | Global variables with pointers, written as `rt::Root` entries in `@go.roots` for the collector to scan. Constants and foreign globals are excluded. |
| **itabs / assert sites** | Static itabs go in `@go.itabs`. Assertion caches (`assert_sites`) are added as roots because they point to tables on the heap. |
| **read-only globals** | Globals that `readonly::find` proves are never written. They are emitted as `constant`, and if no larger than `MAX_COPY`, they are made `available_externally` in other modules. |
| **attributed** | Runtime calls carry memory-effect attributes (`Effects::Read`, `Hidden`, `Args`), except in runtime-internal packages. Calls that only panic get `panics()`: `memory(read) noreturn cold`, or only `noreturn cold` at `-O0` (`set_optimize`). |
| **ipo** | Interprocedural parameter facts (`Emit::interprocedural`, `Emit::ipo`): a parameter for which every known caller passes the same literal is replaced by that literal in the body (design/o5/05), and a parameter never read gets zero from callers (design/o5/06). `DYIGO_IPO_STATS` prints the counts. |
| **checked / after_calls** | `nonnil::checked_on_entry` marks parameters dereferenced on every path before a function can return (`Emit::checked`). After a call of it, the variables passed for them are not nil up to the end of the statement list or the next label (`FuncState::after_calls`), so their nil checks are dropped (design/o5/04). |
| **noundef / dereferenceable_or_null** | Parameters and results of functions with a Go body are `noundef`, except words packed from structs (design/llvm-hints/03, `DYIGO_NO_NOUNDEF`). Pointers to structs with pointers of 8 to 512 bytes whose last field has a size also get `dereferenceable_or_null(size) align a` (`Emit::deref_size`, design/llvm-hints/06, `DYIGO_NO_DEREF`). |
| **open defers** | Deferred calls that are called directly at function end (`FuncState::open`, `defers.rs`). |
| **resumable / checkpoint** | A function whose defer frame takes a checkpoint that recover can resume at (`FuncState::resumable`). |
| **dead variables** | In collecting functions, variables cleared before calls that collect (`liveness::dead_variables`, `clear_dead`). Skipped in package `reflect` unless reflect's own tests are in the program (`Emit::reflect_tests`), since only they set `reflect.callGC`. |
| **drop_checks** | Functions that call nothing unsafe and whose total frame is at most `ROOM` (16 KiB) skip the stack check. They are then no preemption point, so loops that call only them get a poll. |
| **static closure** | The constant func value `<symbol>$f` of a function without captures. |

### Runtime terms ([13 Runtime (crates/rt)](13-Runtime-crates-rt.md))

| Term | Meaning |
|---|---|
| **`rt_*` functions** | Rust functions called by generated code and by `overlay/runtime`. They run on the goroutine stack, are never preempted, and must not block for long except through `proc::rt_gopark` or a system call the scheduler knows about. |
| **hooks** | Go functions in `overlay/runtime` that the Rust runtime calls (`Hooks`: `main`, `error`, `fatal_panic`, `goexit`, scheduler and GC-worker callbacks, `wb_flush`, `record_unlock` and `store_lock_profile` for mLockProfile, ...). Their order follows `HOOKS` in `crates/lower/src/link.rs`. |
| **error kinds** | `Hooks::error` takes a kind code: 0 `errorString`, 1 `plainError`, 2 uncomparable type, 3 nil dereference. |
| **level** | Required x86-64 microarchitecture level. `ZEN3` (35) is the default: v3 plus AES, PCLMULQDQ, VAES, VPCLMULQDQ, SHA and ADX. Chosen with `-march=v1..v4`, `zen3`, `native` or `GOAMD64`. |
| **first_fatal** | Lets only the first thread that reports a fatal error go on. Others wait (`pause`) for it to end the program, as gc's `startpanic_m`. |
| **CPU profiling** | `crates/rt/src/cpuprof.rs`: per-thread CPU-time timers send `SIGPROF`, whose handler pushes frame-pointer stacks into a lock-free ring that the Go side drains into gc's `profBuf`. See [13.13 CPU Profiling](13-Runtime-crates-rt/13.13-Cpu-Profiling.md). |
| **crash fd** | `rt_crash_fd` (from `debug.SetCrashOutput`). The crashing goroutine's stderr output is copied to it. |
| **conservative scanning** | Goroutine stacks are scanned conservatively. This is why one official test fails (README). |
| **ABI0** | gc's assembly calling convention. `.s` files of non-std packages are linked through ABI0 thunks and entries (`Func::abi0`, `abi0_entry`). |

## Internal structure

The terms mostly describe agreements between crates rather than state inside one crate. Three such agreements are easy to break:

```mermaid
sequenceDiagram
    participant LOW as "crates/lower"
    participant ESC as "dyigo_escape"
    participant EM as "dyigo_emit"
    participant RT as "crates/rt"
    LOW->>ESC: "Program with Storage::Heap everywhere"
    ESC->>ESC: "number() assigns Storage::Site(n)"
    ESC->>ESC: "decide() maps Site to Heap, Stack, Shared or Caller"
    ESC->>EM: "Var.heap, Storage, Program.collecting"
    EM->>EM: "loc() picks Loc::Stack or Loc::Boxed"
    EM->>RT: "@go.program with start, roots, itabs, level, hooks"
    RT->>RT: "rt_start checks level, then proc::run_main"
```

1. **Hook order.** `Program::hooks` (TIR), the `[h x ptr]` array in `@go.program` (emit) and the fields of `rt::Hooks` must list the same functions in the same order. Nothing checks this at run time.
2. **Storage lifecycle.** `Expr::new` defaults `mem` to `Storage::Heap`. Escape analysis turns these into `Site`s and then into final decisions. `Emit::object` handles `Caller(off)` as an offset from `%p0` with no write barriers, `Stack` as an alloca, and everything else as `new_object`.
3. **Closure layout.** A closure object's word 0 is the code pointer. Captures follow, stored by value or, for `by_ref` variables, by address (`Emit::make_closure`). The function receives the closure as its `nest` parameter (`r10`).

## Edge cases and invariants

| Constant | Value | Defined in | Meaning |
|---|---|---|---|
| `MAX_VARIABLE` | 128 | `crates/tir/src/lib.rs` | Bytes up to which slices of non-constant size go on the stack. The oracle uses 32. |
| `MAX_FIRST` | 32 | `crates/tir/src/lib.rs` | Size of the first stack array of an append. It matches the oracle because programs can observe the capacity. |
| `MAX_VAR` | 128 KiB | `crates/escape/src/lib.rs` | Largest explicit variable on the stack (from `ir/cfg.go`) |
| `MAX_IMPLICIT` | 64 KiB | `crates/escape/src/lib.rs` | Largest implicit allocation on the stack |
| `MAX_IFACE` | 1024 | `crates/escape/src/lib.rs` | Largest value in an interface that may be on the stack (`walk/convert.go`) |
| batch `MAX` | 32 | `Analysis::batch` | Above this, store tracking is split by group |
| `WHOLE` | 256 | `crates/emit/src/lib.rs` | Variables larger than this are not split (`@dyigo.whole`) |
| `MAX_COPY` | 4096 | `crates/emit/src/lib.rs` | Largest read-only global copied into other modules |
| `ROOM` | 16 KiB | `Emit::drop_checks` | Frame budget below the stack guard |
| `ZEN3` | 35 | `crates/emit/src/lib.rs` | Default level code, as in `crates/rt/src/level.rs` |

- `runtime.staticuint64s` is always emitted `constant`, because reflect relies on faults when it is written.
- `runtime.disableMemoryProfiling` is forced to 1 when `runtime.memProfileInternal` is unused. This mirrors the oracle's linker.
- `rt_start` exits with status 1 and prints the required microarchitecture when `level::has(level)` fails. This happens before `gc::init`.
- Go pointers must never be stored in Rust heap memory, because the collector does not scan it (`crates/rt/src/lib.rs` module docs).
- `Var::heap` is meaningful only when `by_ref()` is true. `Storage::Site` must not survive escape analysis.

Sources:
- README.md
- crates/tir/src/lib.rs
- crates/escape/src/lib.rs
- crates/emit/src/lib.rs
- crates/rt/src/lib.rs
- crates/tir/src/callers.rs
- crates/emit/src/nonnil.rs
- crates/rt/src/cpuprof.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
