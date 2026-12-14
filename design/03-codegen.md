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

Go functions use LLVM's C convention with aggregates passed in pieces. This is
free to differ from gc because nothing outside dyigo observes it. A func value is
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
| `x*y + z` may fuse, explicit conversion prevents it | `contract` flag omitted at first; never any other fast-math flag |
| Nil dereference panics, even if the result is unused | Explicit compare and branch, always. LLVM's ImplicitNullChecks pass (`!make.implicit`) may fold them into faulting instructions later |
| Index and slice bounds panic with exact text | Cold `noreturn` calls carrying index and length |
| Infinite loops are legal | No `mustprogress` |
| Zero-initialised variables | Explicit stores; LLVM removes dead ones |
| Evaluation order of calls, receives, operators | Fixed by the lowering before LLVM sees it |
| Comparing interfaces may panic | Runtime call through the type's `Equal` |

## Escape analysis

Prototype: a variable that is captured or has its address taken is heap
allocated, as are all composite literals whose address is taken, `make` and
`new`. M4 ports `cmd/compile/internal/escape` to TIR. Escape only affects
performance, with the exception of tests that count allocations.

## Panics, defer and recover

A function containing `defer`:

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
followed by a panicking and recovering defer (gc returns 5 in both).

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
- The memory is that of Rust and holds no pointers to Go objects. Nothing is looked up
  while the world is stopped, because a stopped thread may hold the lock of `malloc`:
  for tracebacks of all goroutines only the return addresses are collected then.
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
