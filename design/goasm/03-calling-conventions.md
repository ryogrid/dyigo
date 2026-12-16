# 03 Calls between dyigo's code and assembly

## ABI0

Go's stack-based ABI (`cmd/compile/internal/abi/abiutils.go`, `doc/asm.html`): on entry, `0(SP)` is the return address and the
arguments start at `8(SP)` (the pseudo-register `FP` points there): the receiver first, then each parameter at the next offset aligned
for its type, placed whole (a string is pointer and length, a slice pointer, length and capacity, an interface type word and data word;
structs and arrays keep their own layout and alignment); then the results, starting at an offset aligned to 8; the total rounded up to 8. That total is the `argsize` of `TEXT
·f(SB), flags, $framesize-argsize`. All registers are caller-saved except `SP` and `BP` (the assembler saves `BP` in functions with a
frame); `R14` and `X15` mean nothing in ABI0. The stack pointer is 8-byte aligned, not 16. The direction flag is clear; `MXCSR` and the
x87 control word have their defaults.

The survey (01) found no `<ABIInternal>` function outside the standard library, and the assembler rejects them there.

## dyigo's code calling assembly

For each function declared in Go without a body and defined in assembly (`def pkg.f ABI0` in the symbol ABI file), the emitter generates
`pkg.f` with dyigo's usual signature and calling convention, whose body:

1. computes the ABI0 layout of the parameters and results from the Go signature, and compares it with the `argsize` of the text symbol
   (from `FuncInfo`, read by the converter): gc never checks it (only `go vet`'s `asmdecl` does), so a difference is a warning, and the
   area has the larger of the two sizes; `ArgsSizeUnknown` (`TEXT ·f(SB), $n` without `-argsize`) is accepted;
2. allocates the argument area in its own frame, which dyigo's stack check covers (an array passed by value can be large), and stores the
   arguments into it;
3. calls `rt_call_abi0(code, area, argsize)`;
4. loads the results from the area.

`rt_call_abi0` is a small function in assembly in the Rust runtime (`global_asm!`): it saves the registers that the C ABI keeps
(`rbx`, `rbp`, `r12`–`r15`), reserves `argsize` bytes below the stack pointer after checking them against the stack guard (`fs:0x70`,
growing or failing as dyigo's own prologues do), keeping the stack 16-byte aligned before the call, which ABI0 code accepts; copies the
area there, calls `code`, copies the area back (results are in it), restores the registers and returns.

Inlining: the wrapper is small; LLVM inlines it into callers, leaving the call of `rt_call_abi0`. For leaf functions with few arguments a
direct call with a generated stub per signature is a later optimisation.

## Assembly calling Go code

A reference `ref pkg.g ABI0` to a function written in Go (67 calls in the survey, in simdjson-go and gnark-crypto; symbol ABI files list
references to variables the same way, which the type checker tells apart) gets an ABI0 entry point `pkg.g.abi0`:

- a stub in assembly: `lea rdi, [rsp + 8]` (the argument area of the caller), align the stack to 16 bytes keeping the old value,
  `call pkg.g.abi0.body`, restore the stack pointer, `ret`;
- `pkg.g.abi0.body(area)`, generated in LLVM IR: loads the arguments from `area` by the ABI0 layout, calls `pkg.g`, stores the results
  into `area`.

ABI0 callers expect no register to be preserved, so the stub need not save any; the body follows the C ABI and preserves the callee-saved
registers anyway. Functions referenced this way must exist although no Go code calls them: lowering creates functions on demand
(crates/lower/src/link.rs), so they are forced as exported functions are.

A panic in such a callback that is recovered beyond the assembly frame is safe: dyigo's panics restore registers from a saved checkpoint
(crates/rt/src/panic.rs) instead of unwinding, so assembly needs no unwind tables.

## The runtime functions assembly uses

| Symbol | ABI0 entry in the Rust runtime |
|---|---|
| `runtime·memmove(to, from, n)` | copies, as `memmove` |
| `runtime·morestack_noctxt`, `runtime·morestack` (functions with a context, `NEEDCTXT`) | see stack checks |
| `runtime·memclrNoHeapPointers`, `runtime·memequal` | if needed by tests; not in the survey |
| `runtime·gcWriteBarrier1`…`8` | not in the survey; an error until needed (dyigo's barrier functions differ, `crates/emit/src/barrier.rs`) |
| `runtime·entersyscall`, `exitsyscall` | not in the survey (system calls in assembly are in `golang.org/x/sys`, which dyigo replaces) |

Any other reference to the runtime is an error at link time that names the symbol and the package.

## `g`, stack checks and preemption

dyigo keeps the current goroutine in the thread-local variable `rt_tls_g` (crates/rt/src/asm.rs). Its goroutine structure has gc's
layout only in its first three words (overlay/runtime/runtime2_dyigo.go, crates/rt/src/runtime2.rs): `stack.lo` at 0, `stack.hi` at 8,
`stackguard0` at 16; after that it differs (`m` at 24, `goid` at 56; gc has `m` at 48 and `goid` at 152).

`stackguard0` is a moving limit: dyigo's stacks are reserved large but used from a size of 64 KiB that doubles when a prologue finds the
stack pointer below the limit (`newstack`, crates/rt/src/stack.rs), and it holds gc's preemption value (`stackPreempt`) when the
goroutine is to be preempted (written to `g.stackguard0` and to `fs:0x70`). The assembler's prologue for functions that are not
`NOSPLIT` (cmd/internal/obj/x86/obj6.go; small leaf functions are made `NOSPLIT` by the assembler):

    MOVQ FS:0, R14            ; R_TLS_LE without symbol → rt_tls_g
    CMPQ SP, 16(R14)          ; or, for frames over 128 bytes: LEAQ -(frame-128)(SP), R12; CMPQ R12, 16(R14)
    JLS  more
    ...
    more: CALL runtime·morestack_noctxt(SB)  (runtime·morestack for NEEDCTXT); JMP <entry>

works unchanged against dyigo's `g`. `runtime·morestack_noctxt` and `runtime·morestack` (ABI0, in the Rust runtime, saving all
registers the prologue may use): if `stackguard0` is the preemption value, they yield as a poll does (the goroutine's state is on its
stack, which is scanned conservatively) and return; otherwise they grow the stack as `newstack` does, doubling the size once per call,
since they do not know the frame's size; `JMP <entry>` checks again, so a large frame doubles until it fits; past the reservation, the
overflow is reported as for Go code.

**Code that reads `g`** (`MOVQ (TLS), AX` in petermattis/goid, bytedance/sonic, cloudwego/base64x) gets dyigo's `g`, whose fields past
`stackguard0` are not where gc's are: petermattis/goid reads `goid` at gc's offset through a copy of gc's structure in Go. Such packages
are not supported as they are; for petermattis/goid an overlay that returns dyigo's `goid` is cheap.

## The collector, signals, tracebacks

- **Pointers in assembly frames and argument areas** are found by the conservative scan of stacks, as all of dyigo's frames are.
- **Write barriers**: assembly that stores pointers into the heap must call `runtime·gcWriteBarrier*`, as with gc; none does in the
  survey, so these are an error for now.
- **Preemption**: assembly has no polls; long loops in it delay a stop of the world, as with gc, which cannot preempt assembly either.
- **Faults**: dyigo's signal handler turns a fault into a panic wherever the program counter is (crates/rt/src/signal.rs), so a nil
  pointer passed to assembly panics as with gc.
- **Tracebacks** follow frame pointers (crates/rt/src/symtab.rs), which the assembler saves in functions with a frame; leaf functions
  without a frame are skipped. Names come from DWARF in the executable, read up to the first unit that is not Go: the converter writes a
  small DWARF unit per object (`DW_LANG_Go`, a subprogram with low and high pc per text symbol), linked before the runtime's units.
