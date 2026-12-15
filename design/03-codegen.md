# 03. Code generation

## Values

| Go | LLVM |
|---|---|
| integers, floats | `iN`, `float`, `double` |
| `bool` | `i1` in registers, `i8` in memory |
| pointer, map, chan, func, `unsafe.Pointer` | `ptr` |
| `string` | `{ptr, i64}` |
| slice | `{ptr, i64, i64}` |
| interface | `{ptr, ptr}` (itab or type, data) |
| struct, array | LLVM aggregate with Go's layout |

Sizes and alignments follow `types.SizesFor("gc", "amd64")`, including the padding
after a trailing zero-size field. The layout is computed by us and checked
against LLVM's data layout.

Interface data words follow gc: pointer-shaped types are stored directly,
everything else is boxed. `reflect` depends on this.

## Calls and closures

Go functions use LLVM's convention `swiftcc`: that of C, except that up to four integers are
returned in registers, enough for a value of two words and an error. C functions can call them if
they return less. This is free to differ from gc because nothing outside dyigo observes it.

| Parameter or result | Passed as |
|---|---|
| scalar, string, slice, interface | its parts |
| struct or array of at most four registers | its parts; with several small fields in a word, one integer for each word |
| larger ones | address of memory that nothing modifies during the call; results: memory of the caller, which the function writes |

"Big" values are addresses everywhere in `crates/emit`. LLVM removes the copies of those that nobody
changes, which it cannot do for first-class aggregates.

A func value is
a pointer to a closure object whose first word is the code pointer; the object's
address is passed as a hidden context parameter using `nest`. Every function whose
address is taken declares the parameter, so caller and callee always agree.

`reflect.Value.Call`, `reflect.MakeFunc`, `go` and `defer` need a uniform entry.
For `go` and `defer` the compiler builds a no-argument closure, as gc does. For
`reflect` it emits, per signature, a *call wrapper* that unpacks arguments from a
memory frame and a *make-func stub* for the reverse direction. Frames are laid
out like gc's without argument registers: receiver word, parameters, results.
Both are found through a side table of all func types that have a descriptor,
because `abi.FuncType` has no room for them (D4). The table exists only if
`rt_reflect_calls` is reachable, which `reflect` declares and
`crates/emit/src/calls.rs` defines. See 06 for the matching changes in `reflect`.

## Type descriptors

Layouts follow `internal/abi`. `NameOff`, `TypeOff` and `TextOff` are 32-bit offsets
from a module base in gc. LLVM cannot emit a difference against a symbol defined
in another module, so dyigo uses **absolute addresses**: programs are linked at
fixed addresses below 2 GiB. `resolveNameOff`, `resolveTypeOff` and `textOff` in
`overlay/runtime/type_dyigo.go` are implemented accordingly; negative offsets
stand for what `reflect` registers at run time.

Symbols of types, closures and wrappers depend only on what they stand for, never
on a counter over the program. Otherwise the modules of the library would differ
between programs and the object cache would be useless.

## Semantics LLVM does not share

| Go | Treatment |
|---|---|
| Signed overflow wraps | Plain `add`/`sub`/`mul`, never `nsw` |
| Shift count >= width is defined; negative count panics | Compare and select; check signed counts |
| Division by zero panics; `MinInt / -1` wraps | Explicit check; `-1` handled separately |
| Float to integer out of range is implementation-defined, not UB | Saturating intrinsics are *not* identical to amd64 gc; emit the target conversion to match it |
| `x*y + z` may fuse, also across assignments; an explicit conversion prevents it | From level 3 on the flag `contract`, as gc does (it fuses additions only), and `llvm.arithmetic.fence` for conversions between floats of one type; never any other fast-math flag |
| Nil dereference panics, even if the result is unused | Explicit compare and branch, always. LLVM's ImplicitNullChecks pass (`!make.implicit`) folds most of them into the access that follows, after register allocation. It leaves a table from which the signal handler finds the branch target (`nil_handler` in `crates/rt/src/signal.rs`) |
| Index and slice bounds panic with exact text | Cold `noreturn` calls carrying index and length |
| Infinite loops are legal | No `mustprogress` |
| Zero-initialised variables | Explicit stores; LLVM removes dead ones |
| Evaluation order of calls, receives, operators | Fixed by the lowering before LLVM sees it |
| Comparing interfaces may panic | Runtime call through the type's `Equal` |

## Processor

The default level is called `zen3`: x86-64-v3 with AES, PCLMULQDQ, VAES, VPCLMULQDQ, SHA and ADX, scheduled for
Zen 3 (00-overview). `GOAMD64` or `-march=v1..v4` choose another one with gc's build tags, `-march=native`
all that the machine has. `@go.program` contains the level, which `rt_start` checks before anything
else (`crates/rt/src/level.rs`). `crates/rt` is compiled for v1; routines that need more look at the
processor themselves (`crc32.rs`). Definitions in `intrinsics_v3.ll` exist from level 3 on.

## Facts for LLVM

What the emitter says beyond the plain translation, and why it is true:

- `noalias readonly` for big parameters and for the closure object; `noalias writeonly` for memory of results.
- Memory attributes of functions of `crates/rt`: a collection changes nothing that the program can see. Those that
  can panic read all memory, since deferred functions may look at it.
- `inbounds` for fields and for elements whose index has been checked.
- `!invariant.load` for the type and the methods in itabs.
- Lifetimes of temporaries, which end with the statement, and of large variables (`crates/emit/src/lifetime.rs`).
- `cold` for calls that make errors (`fmt.Errorf`, `errors.New`) or end the program.
- No second check for nil of variables that never change and hold an address.

**Small fields.** Processors cannot forward two stores to one wider load; it waits until they are in the
cache, longer than a copy takes. gc's code and that of LLVM suffer from this when a struct is stored by fields and copied
with vectors. So literals of structs are stored by words, with the small fields of a word put together
(`Emit::flush`); fields of local variables are read and written as parts of their words (`word_of_field`); and copies of
up to 64 bytes out of the frame are made word by word after the optimiser (`crates/llvm/src/late.rs`).

**Not used: type-based aliasing.** Go permits a conversion between pointers of types with the same layout by
`unsafe.Pointer`, and the pointer may then go anywhere. Whole-program knowledge of such conversions would merge nearly all
scalar types, because the runtime, `reflect`, `sync/atomic` and `math` contain them. String data
is not marked as invariant either: `unsafe.String` makes strings of memory that was written before, and the
allocator reuses the memory of strings.

## Inlining and escape analysis

Three passes over TIR run between the lowering and code generation.

**`crates/inline/src/devirt.rs`** puts direct calls in place of calls of interface methods. The
types that can be in an interface are those with a method table whose methods are compiled, the set that also decides which
methods are compiled at all (`Lower::live_type`): everything converted to an interface, and what reflection reaches
from there. If one type implements the interface, the call is direct after the check for nil; with two or
three, of which one is small enough for inlining, it is a chain of comparisons of types. Nothing
is left of the indirect call. Only `reflect.StructOf` can make types with methods at run time; if a package other
than `reflect` refers to it, all calls stay. Func values whose type is that of at most two
functions are compared with these, and the indirect call remains, since C code and `reflect.MakeFunc` make others.
Itabs contain methods with pointer receivers themselves. Wrappers, for other methods, make tail calls.
With `DYIGO_DEVIRT=1` the pass prints the calls by the number of their targets.

Assertions to interface types have a cache of one itab for each place in the code (`rtItab`).

**`crates/inline`** expands calls of small functions, since many allocations are only
found to be local after that: those of constructors, iterators and functions that return
closures. It follows `inl.go`: as far as TIR permits, the same costs
(`dyigo inline -pkg p` prints them, for comparison with `-gcflags=-m=2`), but a budget of 200 instead of 80. Closures with captured
variables are copied with the function around them. An inlined body keeps its function and the
position of the call in `Stmt::Inlined`, from which the debug information of inlined calls
comes, so tracebacks and `runtime.Callers` do not change. Interface calls become static where a
variable is assigned once, with a value of known type. Functions to which nothing refers
afterwards are not compiled. There is no inlining with `-O0`. LLVM inlines further.

**`crates/escape`** is a port of `cmd/compile/internal/escape`: a graph of locations with
dereference counts, loop depths, and summaries of what functions do with their parameters.
Calls of interface methods have the union of the summaries of all possible targets, if these are known
and have been analysed before; components are ordered with that aim.
The whole program is there, so there is no export of summaries, but they are computed
bottom-up over the strongly connected components of calls and references, and depend on
nothing else. So the code of a library function is the same in all programs that contain
it, which the object cache needs. The result is `Var::heap` and a `Storage` for each
allocation. Where TIR is not like gc's syntax tree:

- A `for` loop declares its variables anew for each iteration, with the old value. A
  hidden location outside of the loop carries the value, as gc's rewriting does.
- A variable is captured by reference (`Var::by_ref`) if its address is taken or if it is
  assigned after the first capture. That is decided by the lowering and independent of where
  the variable lives.
- A call through a declaration without body (`Link`) counts as a call of an external
  function: its arguments escape unless the declaration has `//go:noescape`. Otherwise
  pointers that the definition hides as `uintptr` would not be seen.
- Func values that can only be one function are called directly (`Callee::Known`).

Objects on the stack are allocas of the function, one for each place in the code. An
operation in a loop gets the same memory each time, which the loop depth makes safe. The
collector scans stacks completely, so nothing has to be registered. Functions that call `runtime.GC` (`Program::collecting`) have
nothing on the stack but plain variables, because a dead object there would keep others alive. Before such a call they also
clear temporaries of earlier statements.

In two respects it goes further than gc:

- **Stores through pointers.** For gc, `p.f = x` stores to the heap. Here, if `p` can only lead to certain variables and
  allocations (`pointees`, `lead`), `x` flows to these; and a summary also tells which parameters a function stores in
  what another parameter points to (`Leaks::content`). The same goes for elements of slices. An array that `append` has to allocate is on the heap
  even if nothing outlives the function, and can then hold addresses of the frame: nothing follows them, since the collector
  passes over addresses outside of its spans, and stacks never move. Functions that form a component of more than 32
  are first analysed together as gc does, then again one by one with these summaries.
- **Memory of the caller for results** (`variant.rs`). Of a function that returns new objects of constant size there
  is a second variant, `f$buf`, with the address of memory in the frame of the caller as first parameter. Callers use it if the result does
  not escape from them, or pass on memory of their own callers. To find what can be there, the graph is solved a second time,
  with results as a place of its own. Not for functions with closures or `defer`, for the runtime, and for `reflect`, which declares
  `addReflectOff` `noescape` though it keeps the pointer.

Sizes are those of gc: 128 KB for variables, 64 KB for other objects, 32 bytes for the first
array of an append and for results of string operations, a map header with one
group. Only slices made with a size that is not constant have 128 bytes instead of 32. Not ported: moving the array of an appended slice to the heap when it escapes
(`move2heap`), and `string(b)` assigned to a variable whose only use is a map lookup.

`tools/compare-escape.py` compares all decisions with `go build -gcflags='-m -l'`. Accepted
differences: dyigo knows more where generic code is monomorphic and where the overlay replaces
assembly or the runtime; it ignores the contents of maps, which are always on the heap.

### Loops without checks of indices

`crates/inline/src/bounds.rs`, after the escape analysis: an innermost loop without calls and allocations, with a counter
of type `int` that only grows by a constant, gets a second version for the case that a test in front of it shows all its
indices `s[i]`, `s[i+k]` and `s[i-k]` in range. There the checks are left out (`Expr::mem` of the index is `Stack`), so
LLVM can use vectors also for sums: such a loop over 1000 `int64` takes 47 ns instead of 330 (gc 220). LLVM's own pass for this,
`irce`, run on all loops in front of the optimiser, made goopg 1 % slower and its compilation 26 % longer.
`tests/diff/bounds.go` compares results and panics at the edges with gc.

### Literals

Literals made of constants are read-only data from which the variable is copied. A slice literal that nothing
modifies, as the analysis tells, *is* that data.

### Temporary strings

`string(b)` uses the memory of `b` (`Storage::Shared`) in comparisons, map lookups,
concatenations with a constant part, and switches with constant cases; `[]byte(s)` that of `s`
if nothing modifies the result. Constants, zero values and integers below 256 in interfaces
point to static data.

## LLVM across modules

A module contains, as `available_externally`, the functions of other modules that it calls if their text is
shorter than 16 KB, and those that these call, with a limit that shrinks by 0.7 each time (`Modules::imports`). This
is what ThinLTO does, at the cost of parsing them again. The pipeline is `O3`, which compared to `O2` gives
locally hot calls a higher limit for inlining; the limit is 600 instead of 250.

A function that only one other module refers to moves there, and functions that only their own module refers to get
local linkage, so LLVM inlines those with a single call and removes what is left.

Functions that only call such as do not check the stack, and have small frames, do not check it either
(`Emit::drop_checks`), so they count as `gc-leaf-function` for the placement of polls.

**The runtime** (`runtime`, `internal/runtime/*`) relies on its loops not being polled (04). So its functions are not imported
by other modules, do not move, and are not inlined on TIR into other packages if they have loops; the modules of the
runtime import functions of others without polls. Interface calls in it are not devirtualised.

**Barriers** (04) are part of the code before LLVM sees it. Values stored by words either contain no pointers, or go to the frame or a
new object, or have had their barrier, as the copies that `late.rs` splits. `crates/llvm/src/keep.rs` runs after everything else,
since it deals with the addresses that loops compute in the end; unrolled and vectorised loops have more of them, also
vectors of addresses.

## Profiles

`-pgo=file`, or `default.pgo` in the directory of the main package, is a CPU profile in pprof's format as gc
uses it (`crates/pgo`). Positions are lines counted from the start of the function, so it can come from a build by
gc. It is used for:

- inlining of calls on TIR with a cost up to 2000 where they are hot: in the 99 % of the weight of all calls;
- direct calls, guarded by a comparison, of the most frequent target of interface methods and func values;
- weights of branches: the samples of the heaviest line on each side;
- the order of functions in the program (`--call-graph-ordering-file` of lld).

Function counts and a profile summary, with which LLVM would also optimise cold functions for size, are not given.

## Panics, defer and recover

A function containing `defer` (a frame none of whose deferred calls can recover takes no checkpoint, and may call them directly at the
end: design/o2/01-defers.md):

1. keeps a frame record linked into the goroutine, holding a checkpoint;
2. calls the `returns_twice` checkpoint function. It returns 0 first, and 1 when a
   panic raised below has been recovered.

`panic` runs deferred calls on top of the current stack. If one recovers, the
runtime restores the checkpoint of the frame that deferred it; that frame runs
its remaining defers and returns its result variables. `runtime.Goexit` uses the
same path without being recoverable.

**State that survives recovery.** LLVM does not know that a panicking call can
return to the checkpoint, and promotes allocas even in functions that call
`returns_twice`. Being "in memory" is therefore not enough. Every slot read on the
recovery path, which means *all result slots, named or not*, is accessed with
`volatile`. `return x` in such a function first stores to the result slot. A
regression test covers `r = 5; mayPanic(); r = 6` and an unnamed `return 5`
followed by a panicking and recovering defer (gc returns 5 in both). Other variables of
the frame are only read by deferred closures, through their address, so LLVM keeps stores to
them before every call.

**Who may recover.** The rule is that `recover` works only in the function called
directly by the panic sequence, ignoring compiler-made wrappers. Return
addresses cannot decide this: tail calls forward them, and thunks hide them.
dyigo uses an explicit handshake:

- before the panic sequence runs a deferred thunk, it arms the goroutine;
- the thunk, knowing the real callee, names its code pointer. Only the first
  thunk after arming does so; wrappers forward it to their target, and so do
  closures of `reflect.MakeFunc` and method values made by reflection. A function
  called by a deferred `Value.Call` may not recover, as in gc;
- a function that contains `recover` compares the named pointer with its own
  address on entry, clears it, and keeps the panic it may recover as a *token*;
- `recover()` uses the token and returns nil without one;
- `defer recover()` uses the token of the *enclosing* function.

In a range-over-func body, `defer` belongs to the outer function: the body closure
receives the outer frame record, as gc does with `deferrangefunc`.

## Debug information and tracebacks

`runtime.Callers`, panic traces and `log` line numbers need a mapping from code
addresses to functions and lines. It is read **from the DWARF of the executable at
run time**, when it is first wanted (`crates/rt/src/symtab.rs`, with the crates
`gimli` and `addr2line`). The alternative, a compact table built after linking,
would cost time in every build, needs a second link or a file format of its own, and
would be derived from the same DWARF.

- Opening `/proc/self/exe` and the first lookup take 1 to 2 ms. Everything found is
  cached for ever by address; `runtime.Callers` then costs about as much as in gc.
- Like gc's, `runtime.Callers` returns one address per call in the source. How many
  calls were inlined at a return address is only known from the DWARF, so the first
  sight of each return address is a lookup even there.
- Calls around inlined ones have no address of their own (gc inserts instructions
  that do nothing). They get *virtual addresses* from 2^62 on, which `FuncForPC` and
  `CallersFrames` understand. So do return addresses behind which the code of
  another function begins, after calls that do not return.
- The memory is that of Rust and holds no pointers to Go objects.
- A stripped executable has no tracebacks; names are then empty.

Each function has a `DISubprogram` with gc's name for it (`Func::name` in TIR), which
differs from the symbol where symbols must be unique. `artificial` marks wrappers,
which tracebacks leave out as in gc, and the linkage name ends in `(...)` if the
function has parameters, whose values are not shown.

Every call has a position, that of the operator as in gc: the parenthesis of a call,
the dot of a selector. Expressions of TIR that may panic carry it, too. Calls are
marked `nomerge`, since merged calls have no line.

Stacks are walked by frame pointer: generated functions have
`"frame-pointer"="all"`, and `.cargo/config.toml` sets the same for `crates/rt`, whose
frames lie between a panic and the deferred functions. Tail calls would remove
frames that Go shows, so generated functions carry `"disable-tail-calls"`.
