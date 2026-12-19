# Runtime (crates/rt)

<details>
<summary>Relevant source files</summary>

- [`crates/rt/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/rt/Cargo.toml)
- [`crates/rt/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/lib.rs)
- [`crates/rt/src/proc.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/proc.rs)
- [`crates/rt/src/runtime2.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/runtime2.rs)
- [`overlay/runtime/rt.go`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/overlay/runtime/rt.go)
- [`overlay/runtime/proc.go`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/overlay/runtime/proc.go)
- [`crates/lower/src/link.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/lower/src/link.rs)
- [`crates/emit/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/lib.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)
- [`crates/rt/src/cpuprof.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/rt/src/cpuprof.rs)

</details>

`crates/rt` is the Rust half of the dyigo runtime. The crate `dyigo-rt` builds the library `dyigo_rt` as both a `staticlib` and an `rlib` (`crates/rt/Cargo.toml`), and its only dependencies are `libc` and `addr2line`. The crate doc comment in `crates/rt/src/lib.rs` describes it as a port of the scheduler of the official Go runtime, plus whatever the allocator and collector need from the system. The allocator and collector themselves are compiled from Go in the overlay runtime package (see [14 Standard Library Overlay](14-Standard-Library-Overlay.md)). The driver links every program against `libdyigo_rt.a`. It looks for the library next to the compiler executable, or at the path in `DYIGO_RT` (`crates/driver/src/main.rs`).

Control enters the crate in three ways:
- **Program start.** The emitted C `main` calls `rt_start(@go.program, argc, argv)` (`crates/emit/src/lib.rs`).
- **Calls from generated code and overlay Go code.** These go to `#[no_mangle] extern "C"` functions named `rt_*`. The Go side declares them with `//go:linkname` in `overlay/runtime/rt.go`.
- **Calls back into Go.** The crate calls Go code through the function-pointer table `Hooks`, which the compiler fills in from the list `HOOKS` in `crates/lower/src/link.rs`.

## Components

- [13.1 Runtime Entry, OS Services and Printing](13-Runtime-crates-rt/13.1-Runtime-Entry-OS-Services-and-Printing.md): `rt_start`, the processor-level check, crash output, and the OS wrappers (`rt_write`, `rt_nanotime`, `rt_exit`, ...).
- [13.2 Scheduler Data Structures](13-Runtime-crates-rt/13.2-Scheduler-Data-Structures.md): the `#[repr(C)]` mirrors of the Go types `g`, `m`, `p` and `schedt` in `runtime2.rs`, and the layout check that keeps them in sync.
- [13.3 Goroutine Scheduler](13-Runtime-crates-rt/13.3-Goroutine-Scheduler.md): `proc.rs`, the ported scheduler: `newproc`, `gopark`/`goready`, run queues, `sysmon`, and `procresize`.
- [13.4 Goroutine Stacks and Context Switches](13-Runtime-crates-rt/13.4-Goroutine-Stacks-and-Context-Switches.md): `stack.rs` and `asm.rs`: stack reservation, `rt_gogo`, `rt_mcall`, `rt_systemstack`.
- [13.5 Defer, Panic and Recover](13-Runtime-crates-rt/13.5-Defer-Panic-and-Recover.md): `panic.rs`: `rt_panic`, unwinding, and `recover`.
- [13.6 Garbage Collector Integration](13-Runtime-crates-rt/13.6-Garbage-Collector-Integration.md): `gc.rs`: the address space, roots, and the hooks into the collector, which is written in Go.
- [13.7 Symbol Tables and Tracebacks](13-Runtime-crates-rt/13.7-Symbol-Tables-and-Tracebacks.md): `symtab.rs`: `rt_callers`, `rt_pc_frames`, `rt_traceback` via `addr2line`.
- [13.8 Signal Handling](13-Runtime-crates-rt/13.8-Signal-Handling.md): `signal.rs`: installing handlers, `sigpanic`, and delivering signals to `os/signal`.
- [13.9 Network Poller, Timers and Tracing Stubs](13-Runtime-crates-rt/13.9-Network-Poller-Timers-and-Tracing-Stubs.md): `netpoll.rs` and the timer hooks.
- [13.10 cgo Calls Between Go and C](13-Runtime-crates-rt/13.10-cgo-Calls-Between-Go-and-C.md): `cgo.rs`: `rt_cgocall`, callbacks, and extra Ms.
- [13.11 Runtime Types, Interfaces, Maps and Strings](13-Runtime-crates-rt/13.11-Runtime-Types-Interfaces-Maps-and-Strings.md): `types.rs`, `iface.rs`, `strings.rs`.
- [13.12 Accelerated Primitives: Crypto, CRC, Memory and Randomness](13-Runtime-crates-rt/13.12-Accelerated-Primitives-Crypto-CRC-Memory-and-Randomness.md): `aes.rs`, `sha.rs`, `crc32.rs`, `bytealg.rs`, `memmove.rs`, `chacha8.rs`, `getrandom.rs`, `goasm.rs`, `level.rs`.
- [13.13 CPU Profiling](13-Runtime-crates-rt/13.13-Cpu-Profiling.md): `cpuprof.rs`: per-thread CPU-time timers, the `SIGPROF` sampler, and the sample ring read by `runtime/pprof`.

## Subsystem diagram

```mermaid
flowchart TD
    EMIT["crates/emit: C main and go.program"] -->|"rt_start(Program)"| LIB["lib.rs: rt_start"]
    LINK["crates/lower/src/link.rs: HOOKS"] -->|"fills Program.hooks"| EMIT
    LIB --> LEVEL["level.rs: CPU level check"]
    LIB --> GC["gc.rs: init"]
    LIB --> STACK["stack.rs: init"]
    LIB --> SIG["signal.rs: init"]
    LIB --> PROC["proc.rs: run_main"]
    PROC -->|"hooks.schedinit, hooks.main"| OVL["overlay/runtime: rtSchedinit, rtMain"]
    OVL -->|"rt_* via rt.go linknames"| PROC
    PROC --> R2["runtime2.rs: G, M, P, Schedt"]
    PROC --> ASM["asm.rs: context switch"]
    PROC --> NET["netpoll.rs"]
    PROC -->|"sync_thread, stop_thread"| PROF["cpuprof.rs: CPU profile timers"]
    OVL -->|"rt_panic"| PANIC["panic.rs"]
    PANIC --> SYM["symtab.rs: tracebacks"]
    SIG -->|"hooks.sigpanic"| OVL
    OVL -->|"rt_cgocall"| CGO["cgo.rs"]
    CGO -->|"hooks.cgocallback"| OVL
    GENCODE["generated code"] -->|"rt_* helpers"| TYPES["types.rs, iface.rs, strings.rs"]
    GENCODE -->|"rt_* helpers"| PRIM["aes.rs, sha.rs, crc32.rs, memmove.rs"]
```

## Data flow

1. **Entry.** The emitted `main(argc, argv)` calls `rt_start(@go.program, argc, argv)` (`crates/emit/src/lib.rs`). `crates/rt/src/lib.rs:rt_start` stores the `Program` pointer and the arguments, calls `os::checkfds()`, and then checks the processor level that the code was compiled for, using `level::has`. If the CPU lacks that level, it prints a message and calls `_exit(1)`. Next it sets `asm::WIDE`, then calls `gc::init()`, `stack::init()` and `signal::init()`, and finally `proc::run_main()`.
2. **Scheduler setup.** `crates/rt/src/proc.rs:run_main` reserves `ALLGS`, `rt_allgs` and `rt_allp` through `gc::reserve`, and allocates `M0`. It switches to the g0 stack of `M0`, then calls the Go hook `schedinit`, which is `runtime.rtSchedinit` in `overlay/runtime/proc.go`. That hook checks the struct layouts (`rtLayout`, which calls `rt_check_layout`), parses `GODEBUG`, and initialises the allocator. It returns the number of Ps, and `run_main` passes that count to `procresize`.
3. **Main goroutine.** `run_main` queues `main_start` with `newproc` and enters the scheduler with `rt_mstart`. `main_start` starts a `sysmon` thread and calls `hooks().main(program().start)`, which is `runtime.rtMain`. That function enables the GC, sets up cgo if the program uses it, and calls `start`, the function value that runs every package `init` and then `main.main`.
4. **Steady state.** Go code in the overlay runtime calls into the crate through the declarations in `overlay/runtime/rt.go`. Examples are `rt_gopark`, `rt_goready`, `rt_newproc1`, `rt_lock` and `rt_unlock` for scheduling; `rt_signal_*` for signals; `rt_cgocall` for cgo; and `rt_panic`, `rt_callers` and `rt_traceback` for panics. The crate calls back into Go through `Hooks`: for example `goexit` to run a new goroutine's function, the timer hooks, and the GC worker hooks.
5. **Errors and exit.** The crate raises Go runtime errors through `hooks.error`, using `crates/rt/src/lib.rs:runtime_error`, `plain_error`, `uncomparable` and `nil_dereference`. `write_stderr` also copies crash output to the descriptor set by `rt_crash_fd`, but only while the current goroutine is the one recorded by `rt_crashing`.

```mermaid
sequenceDiagram
    participant CM as "C main (emit)"
    participant RT as "lib.rs rt_start"
    participant PR as "proc.rs run_main"
    participant GO as "overlay/runtime"
    CM->>RT: "rt_start(go.program, argc, argv)"
    RT->>RT: "level check, gc/stack/signal init"
    RT->>PR: run_main()
    PR->>GO: "hooks.schedinit(argc, argv)"
    GO-->>PR: number of Ps
    PR->>PR: "procresize, newproc(main_start), rt_mstart"
    PR->>GO: "hooks.main(program.start) = rtMain"
    GO->>GO: "package inits, main.main"
    GO->>PR: "rt_gopark / rt_goready / rt_newproc1 ..."
```

## Shared data types

The compiler and the runtime share one record, `Program`. `crates/emit` emits it as `@go.program`, and `rt_start` stores it in the static `PROGRAM`. Every component reads it through `program()`.

```rust
// crates/rt/src/lib.rs:Program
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

- `start` is a Go func value. `Code` is `*const u8`, and all Go functions take their closure context in `r10`.
- `roots`/`nroots` describe the global data that the collector scans.
- `itabs` and `typelinks` are exposed to Go through `rt_itabs` and `rt_typelinks`.
- `level` is checked against the CPU in `rt_start`. The value `level::ZEN3` (35) means a Zen 3 class CPU.

```rust
// crates/rt/src/lib.rs:Root
#[repr(C)]
pub struct Root {
    pub ptr: *const u8,
    pub size: usize,
    pub n: usize,
    /// Which words of each of the n elements contain pointers.
    pub mask: *const u8,
}
```

`Hooks` (`crates/rt/src/lib.rs:Hooks`) is a `#[repr(C)]` table of 31 `extern "C" fn` pointers. These are the Go functions that the Rust side calls: `main`, `error`, `fatal_panic`, `sigpanic`, `goexit`, the timer hooks (`check_timers`, `take_timers`), the bubble hooks, `cgocallback`, and the scheduler and GC hooks (`schedinit`, `minit`, `proc_init`, `acquirep`, `find_gc_worker`, `sysmon`, `wb_flush`, ...), and the two lock-profile hooks `record_unlock` and `store_lock_profile` (`runtime.rtRecordUnlock` and `runtime.rtStoreLockProfile`), which record contention of a runtime lock that the current M released and store it once the M holds no lock. Its field order must match `HOOKS` in `crates/lower/src/link.rs`, which names the Go symbols. For example, the first entries are `runtime.rtMain`, `runtime.rtError`, `runtime.rtFatalPanic`, `runtime.rtSigpanic` and `runtime.rtGoexit`.

The goroutine, thread and processor records `G`, `M`, `P` and `Schedt` in `runtime2.rs` are shared between Rust and Go. Their definitions are covered in [13.2 Scheduler Data Structures](13-Runtime-crates-rt/13.2-Scheduler-Data-Structures.md).

## Key design decisions

- **Split runtime.** The scheduler, stacks, signals, tracebacks and OS calls are in Rust. The allocator, collector and timers stay in Go, compiled from the upstream runtime together with `overlay/runtime`. Each half calls the other only through the `rt_*` C-ABI functions and the `Hooks` table.
- **No Go pointers in Rust heap memory.** The crate doc says that the collector does not scan Rust heap memory. For that reason, the scheduler's tables (`ALLGS`, `rt_allgs`, `rt_allp`) are placed in memory reserved by `gc::reserve`.
- **`rt_*` functions run on the goroutine's stack.** They are not preempted and do not check the stack. They must not block for long, except through `proc::rt_gopark` or in a system call that the scheduler knows about (`crates/rt/src/lib.rs` crate doc).
- **Layout check at startup.** Go and Rust each define `g`, `m`, `p` and `schedt`. `rt_check_layout` compares field offsets that Go computes against those that Rust computes, so a mismatch is caught when the program starts.
- **Fixed CPU baseline.** Code is compiled for an AMD64 microarchitecture level, and `rt_start` refuses to run on a CPU below that level.

Sources:
- crates/rt/Cargo.toml
- crates/rt/src/lib.rs
- crates/rt/src/proc.rs
- crates/rt/src/runtime2.rs
- overlay/runtime/rt.go
- overlay/runtime/proc.go
- crates/lower/src/link.rs
- crates/emit/src/lib.rs
- crates/driver/src/main.rs
- crates/rt/src/cpuprof.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
