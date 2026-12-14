# Runtime (dyigo-rt)

<details>
<summary>Relevant source files</summary>

- [`crates/rt/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/rt/src/lib.rs)
- [`design/04-runtime.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/04-runtime.md)

</details>

The runtime has two halves. The Rust crate in `crates/rt/` (package name `dyigo-rt`) exports C-ABI functions named `rt_*`, called both by generated code and by the second half: package `runtime` written in Go, assembled from unchanged official Go runtime files plus dyigo's overlay files. The crate's own summary is that it is "a port of the scheduler of the official runtime, and what its allocator and collector, which are compiled from Go, need of the system" (`crates/rt/src/lib.rs`). The scheduler, stack handling, netpoll, signals and low-level primitives are Rust; the allocator and garbage collector are the official Go files compiled like the rest of the program. All panic values and messages are constructed on the Go side.

Control enters at `crates/rt/src/lib.rs:rt_start`, which receives a `Program` descriptor built by the compiler — entry point, GC roots, interface tables, type links, required CPU level, and a table of `Hooks` function pointers into the Go runtime — and never returns. From then on, generated code calls `rt_*` functions for scheduling, allocation support, interface conversion, panics and printing, while the Rust scheduler calls back into Go through the hooks for GC workers, timers, finalizers and program start. Neighbouring subsystems are [10 LLVM Code Generation](10-LLVM-Code-Generation.md), which emits the calls and safepoint polls this runtime relies on, [12 Standard Library Overlay (Go Side)](12-Standard-Library-Overlay-Go-Side.md), which supplies the Go half, and [13 cgo and the C ABI](13-cgo-and-the-C-ABI.md) for calls into C.

## Components

- [11.1 Scheduler, Goroutines and Stacks](11-Runtime-dyigo-rt/11.1-Scheduler-Goroutines-and-Stacks.md) — the Rust port of the Go scheduler (`proc.rs`, `runtime2.rs`, `stack.rs`, `asm.rs`): G/M/P state, run queues, `sysmon`, stack growth and switching.
- [11.2 Garbage Collector Interface](11-Runtime-dyigo-rt/11.2-Garbage-Collector-Interface.md) — the seam between Rust and the Go-compiled allocator and collector (`gc.rs`): roots, write-barrier support, world stopping and GC worker hooks.
- [11.3 Interfaces, Type Identity and Symbol Table](11-Runtime-dyigo-rt/11.3-Interfaces-Type-Identity-and-Symbol-Table.md) — interface conversion and type identity (`iface.rs`, `types.rs`) plus traceback and symbol lookup (`symtab.rs`).
- [11.4 Panic, Defer and Signals](11-Runtime-dyigo-rt/11.4-Panic-Defer-and-Signals.md) — panic and defer machinery (`panic.rs`) and Unix signal handling (`signal.rs`), with messages built by the Go hooks.
- [11.5 Netpoll, OS Interface and Locking](11-Runtime-dyigo-rt/11.5-Netpoll-OS-Interface-and-Locking.md) — the epoll-based poller (`netpoll.rs`), OS services (`os.rs`) and futex-based runtime locks (`lock.rs`).
- [11.6 Runtime Primitives: bytealg, Strings and Printing](11-Runtime-dyigo-rt/11.6-Runtime-Primitives-bytealg-Strings-and-Printing.md) — byte and string operations, checksums and low-level output (`bytealg.rs`, `strings.rs`, `crc32.rs`, `print.rs`).

Two modules sit outside those groupings: `level.rs` defines the x86-64 feature levels shared with the compiler, and `cgo.rs` supports the C ABI of section 13. The full module list is declared in `crates/rt/src/lib.rs`: `asm`, `bytealg`, `cgo`, `crc32`, `gc`, `iface`, `level`, `lock`, `netpoll`, `os`, `panic`, `print`, `proc`, `runtime2`, `signal`, `stack`, `strings`, `symtab` and `types`.

## Subsystem diagram

```mermaid
flowchart TD
    GEN["Generated code from section 10"]
    DESC["Program descriptor and Hooks in lib.rs"]
    START["rt_start in crates/rt/src/lib.rs"]
    PROC["Scheduler proc.rs and runtime2.rs"]
    STACK["Stacks and asm stack.rs, asm.rs"]
    GC["GC interface gc.rs"]
    GORT["Go runtime overlay and official files"]
    IFACE["Interfaces and types iface.rs, types.rs, symtab.rs"]
    PANIC["Panic and signals panic.rs, signal.rs"]
    NET["Netpoll, OS, locks netpoll.rs, os.rs, lock.rs"]
    PRIM["Primitives bytealg.rs, strings.rs, print.rs"]
    OS["Linux: futex, epoll, signals, mmap"]
    GEN -->|"rt_* calls and polls"| PROC
    GEN -->|"rt_* calls"| GC
    GEN -->|"rt_* calls"| IFACE
    GEN -->|"rt_* calls"| PANIC
    GEN -->|"rt_* calls"| PRIM
    DESC --> START
    START --> PROC
    START --> GC
    START --> PANIC
    PROC --> STACK
    PROC --> NET
    PROC -->|"Hooks callbacks"| GORT
    GC -->|"Hooks callbacks"| GORT
    GORT -->|"rt_* and scheduler calls"| PROC
    GORT -->|"allocation and collection"| GC
    NET --> OS
    PANIC --> OS
    STACK --> OS
```

## Data flow

1. The compiler emits a `Program` descriptor and generated code calls `crates/rt/src/lib.rs:rt_start` with it plus `argc` and `argv`. `rt_start` stores both in the statics `PROGRAM` and `ARGS`, so `crates/rt/src/lib.rs:program` can hand any module a `&'static Program`.
2. `rt_start` checks the file descriptors (`os::checkfds`), then verifies the host CPU against `Program.level` with `level::has`. On a mismatch it writes an explanation to stderr and exits with status 1 before any Go code runs; the `ZEN3` level gets a message naming the extra instruction sets.
3. It records whether wide vectors may be used (`asm::WIDE`, set when the level is at least 3), then initialises the GC interface, stacks and signals (`gc::init`, `stack::init`, `signal::init`), in that order.
4. `proc::run_main` starts the scheduler, which eventually calls the Go hook `Hooks.main` with `Program.start`, the func value that initialises all packages and calls `main.main`.
5. During execution, generated code calls `rt_*` functions directly. They run on the goroutine's own stack, are not preempted, and need not check the stack, but must not block for long except by parking (`proc::rt_gopark`) or in a system call the scheduler knows about — the contract stated at the top of `crates/rt/src/lib.rs`.
6. The Rust side calls into Go only through `Program.hooks`: starting the program, raising runtime errors, running timers, finding and assigning GC workers, waking finalizers, `sysmon` duties, and cgo callbacks. Conversely, the Go runtime calls Rust scheduler and system functions, for example to stop the world, ready goroutines, or hand off a P.
7. Runtime errors raised in Rust are funnelled through helpers such as `crates/rt/src/lib.rs:runtime_error`, `plain_error`, `uncomparable` and `nil_dereference`, which invoke `Hooks.error` with a small integer code; the Go side builds the actual panic value.
8. Crash output has its own path: `rt_crash_fd` and `rt_crashing` record the crash-output descriptor and the crashing goroutine, and `write_stderr` mirrors output to that descriptor when the crashing goroutine itself writes.

## Shared data types

### `Program` — `crates/rt/src/lib.rs:Program`

```rust
/// What the compiler tells the runtime about the program (crates/emit/src/lib.rs).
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
```

This is the whole compiler-to-runtime contract in one `#[repr(C)]` struct: where to start, which static data ranges are GC roots, where the interface tables and type links live, what CPU the code was compiled for, and how to call back into Go. `Code` is `*const u8`, the address of a Go function's code; all Go functions take their closure context in register `r10`, which functions without captures ignore.

### `Root` — `crates/rt/src/lib.rs:Root`

```rust
#[repr(C)]
pub struct Root {
    pub ptr: *const u8,
    pub size: usize,
    pub n: usize,
    /// Which words of each of the n elements contain pointers.
    pub mask: *const u8,
}
```

A `Root` describes `n` consecutive elements of `size` bytes starting at `ptr`, with `mask` saying which words of each element contain pointers. These are the static-data roots the collector scans; the compiler emits pointer masks for variables, and the program builds its GC data mask from them at startup.

### `Hooks` — `crates/rt/src/lib.rs:Hooks`

```rust
/// Go functions called by this library, in the order of HOOKS in
/// crates/lower/src/link.rs. They are defined in overlay/runtime.
#[repr(C)]
pub struct Hooks {
    pub main: extern "C" fn(*const Code) -> !,
    pub error: extern "C" fn(i64, *const u8, usize) -> !,
    pub fatal_panic: extern "C" fn(*mut panic::Panic) -> !,
    pub sigpanic: extern "C" fn(u32, usize, usize, usize) -> !,
    /// Calls the function of a new goroutine.
    pub goexit: extern "C" fn(*const Code),
    /// (*timers).check(now): returns the time, when the next timer expires and whether any ran.
    pub check_timers: extern "C" fn(*mut u8, i64, *mut i64, *mut u64) -> i64,
    /// Moves timers from the second to the first.
    pub take_timers: extern "C" fn(*mut u8, *mut u8),
    /// The goroutine changes between two statuses, and other activity starts (1) or ends (-1).
    pub bubble_status: extern "C" fn(*mut u8, *mut G, u32, u32),
    pub bubble_active: extern "C" fn(*mut u8, i64),
    pub cgocallback: extern "C" fn(cgo::CFunc, *mut libc::c_void, bool),
    // See overlay/runtime/proc_gc_dyigo.go.
    pub schedinit: extern "C" fn(i32, *const *const u8) -> i32,
    pub minit: extern "C" fn(*mut M),
    pub proc_init: extern "C" fn(*mut P, i32),
    pub proc_destroy: extern "C" fn(*mut P),
    pub procs_resized: extern "C" fn(i32, i32, i64),
    pub acquirep: extern "C" fn(*mut P),
    pub proc_idle: extern "C" fn(*mut P, i64, bool),
    pub find_gc_worker: extern "C" fn(*mut P, i64) -> *mut G,
    pub assign_gc_worker: extern "C" fn(*mut P, i64) -> bool,
    pub release_next_worker: extern "C" fn(*mut P),
    pub should_schedule_worker: extern "C" fn(*mut P) -> bool,
    pub need_idle_worker: extern "C" fn() -> bool,
    pub idle_worker: extern "C" fn(*mut P) -> *mut G,
    pub wake_finalizers: extern "C" fn(),
    pub sysmon: extern "C" fn(i64) -> bool,
    pub goroutine_ends: extern "C" fn(*mut G),
    pub add_scannable: extern "C" fn(*mut P, i64),
    /// A goroutine was runnable for this time before it ran.
    pub time_to_run: extern "C" fn(i64),
    pub wb_flush: extern "C" fn(),
}
```

The field order is part of the ABI: it must match the `HOOKS` list in the compiler's linking code, and the functions themselves are defined in the Go overlay. The first group covers program start, errors, panics, timers, synctest bubbles and cgo callbacks; the second, larger group is the scheduler/GC seam — P lifecycle, GC worker assignment, finalizer wakeup, `sysmon`, and write-barrier flushing. `G`, `M` and `P` are the scheduler structures from `runtime2.rs`, detailed in [11.1 Scheduler, Goroutines and Stacks](11-Runtime-dyigo-rt/11.1-Scheduler-Goroutines-and-Stacks.md); their first parts are also declared in Go, and the program compares field offsets at startup.

## Key design decisions

- **Scheduler in Rust, allocator and collector in Go.** The scheduler is a port of the official one because it runs on g0, partly without a P, and switches stacks. The allocator and collector are the official Go files compiled unchanged — identical size classes, pacer and messages by construction, and they track new Go versions without retranslation (`design/04-runtime.md`).
- **Code without a P must not touch the heap.** Netpoll, `sysmon` and P hand-off can run while a collection does not wait for them. Keeping that code in Rust makes accidental Go allocation impossible, which the design names as the main reason for the split.
- **Go pointers never live in Rust heap memory.** The collector does not scan Rust allocations, so the crate convention is that Go pointers are held only where the collector can see them — on goroutine stacks, or in scheduler structures scanned as roots, with `gc::shade` called when Rust stores a heap pointer there.
- **Cooperative preemption.** There is no asynchronous preemption by signal, because LLVM cannot mark instruction ranges as unsafe points the way gc can. Goroutines stop at function-entry stack checks and at loop polls inserted by LLVM's `place-safepoints` pass; preemption poisons the stack guard so the next check or poll parks the goroutine.
- **Contiguous reserved stacks instead of copying stacks.** All stacks live in one `MAP_NORESERVE` mapping; nothing moves when a stack grows, the guard is not at the real end, and 512 KB below the guard is reserved for unchecked code such as `rt_*` functions and libc. The trade-off is address space and a lower effective recursion limit than gc's 1 GB.
- **Conservative stack scanning.** LLVM supplies no stack maps, so stacks are scanned conservatively and objects can live longer than under gc. Generated code compensates by keeping base pointers visible across loops, as described in [10 LLVM Code Generation](10-LLVM-Code-Generation.md).
- **`g` lives in TLS, accessed by single instructions.** LLVM caches thread-local addresses across calls that switch threads, so there are exactly two such variables — the current `g` and the stack guard — reached through the segment register in `asm.rs`; no `thread_local!` or `errno` may live in a frame that switches stacks.
- **Fidelity to the official runtime where visible.** Signal actions, `GODEBUG` handling, crash output, exit codes (2 for a panic) and the exact text of runtime errors follow the official runtime, and tests compare them. Known gaps include execution traces, CPU profiles and lock-contention profiles, which are not ported.

Sources:
- `crates/rt/src/lib.rs`
- `design/04-runtime.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
