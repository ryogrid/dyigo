# 04. Runtime

The runtime has two parts. The Rust crate `rt` exports C-ABI functions named `rt_*`,
called by generated code and by the second part: package `runtime` in Go, made of
files of the oracle (listed in `overlay/MANIFEST`) and of `overlay/runtime`. All panic
values and messages are made in Go. `rt` calls Go through a few hooks in the program
descriptor (`crates/lower/src/link.rs`).

There are two generations. The scheduler of the second one, a port of the oracle's, is
in use (M5). The collector is still that of the first, the prototype; M6 replaces it.

## Scheduler

### What is Rust, what is Go

| Component | Where | Why |
|---|---|---|
| `proc.go`: G, M, P, queues, `sysmon`, system calls, stopping the world, `checkdead` | `rt/src/proc.rs`, names as in the oracle | Runs on g0, partly without a P, and switches stacks |
| `lock_futex.go`, `stack.go`, `netpoll_epoll.go`, `asm_amd64.s` | `lock.rs`, `stack.rs`, `netpoll.rs`, `asm.rs` | The same |
| `cgocall.go`, `signal_unix.go` | `cgo.rs`, `signal.rs` | Runs on g0 and in signal handlers |
| `chan.go`, `select.go`, `sema.go`, `coro.go`, `runtime2.go` (constants, `sudog`), `cgroup_linux.go` | Official files, **unchanged** | They only need `gopark`, `goready`, `lock`, `unlock`, `mcall`, `systemstack`, `getg` |
| `time.go`, `netpoll.go`, `synctest.go` | Official files; `overlay/runtime` replaces the links to the poller and to the heap | The same. Expired timers run on g0 with a P, as in the oracle |
| `LockOSThread`, `GOMAXPROCS`, caches of sudogs, the start of the program | `overlay/runtime/proc.go` | Mostly copies of functions of the oracle |

`g`, `m` and `p` are Rust structures. Their first parts are declared in Go as well
(`overlay/runtime/runtime2_dyigo.go`), and the program compares the offsets when it starts.
They are not in memory that the collector manages; it scans all of them as roots.

Code that may run **without a P** (`netpoll`, `sysmon`, handing off a P) must not touch
the heap, since a collection does not wait for it. This is the main reason for having it in Rust,
where it cannot allocate Go memory by accident.

### Differences forced by LLVM and Rust

| Go runtime | dyigo |
|---|---|
| `g` in a register | `g` in TLS. LLVM caches thread-local *addresses* across calls that switch threads, in Rust code as well as in generated code. So there are two variables only, `g` and the stack guard, accessed by single instructions with the segment register (`rt/src/asm.rs`). No `thread_local!` or `errno` may live in a frame that switches. `crates/driver/tests/tls.rs` looks for violations in the disassembly |
| `gogo`/`mcall` in Plan 9 assembly | `global_asm!` routines that push the callee-saved registers as a `Saved` and store the stack pointer in `g.sched` |
| Copying stacks | Contiguous reserved stacks, see below |
| `//go:nosplit` | Honoured in the packages `runtime`, `internal/runtime/*` and `syscall`: no check, so no preemption. Elsewhere it has no effect |
| `//go:systemstack` | Functions of `rt` run on the stack of the goroutine, which has room for them below the guard. Goroutines are preempted only in generated code, so they need no protection from that. Only the scheduler, collections and C code run on g0 |
| Asynchronous preemption by signal | **Cooperative**: checks at function entry and polls in loops. gc can mark instruction ranges as unsafe points (write barriers, for instance); LLVM cannot |

### Stack checks and polls

Generated functions have LLVM's attribute `split-stack`. Its prologue

```
cmp rsp, fs:[0x70]     ; for frames of 256 bytes or more: rsp minus the size
jbe slow
```

runs before the frame is made, once per machine function after inlining. The word at
fs:0x70 belongs to split stacks according to the ABI; we keep the stack guard of the
current goroutine there. The slow path calls `__morestack`, which LLVM expects to
continue on another stack; ours calls `newstack` and continues on the same one. Linkers
would widen the check in functions that call C code, so the note in the object
file that asks for it is renamed (`crates/llvm`). The check costs about 12 % in `fib(40)`,
which is then as fast as with gc.

Preemption poisons the guard: both `g.stackguard0` and the word of the thread, whose address is
in the M. A lost write in a race is repeated, every 100 us when stopping the world and by
each round of `sysmon`.

Loops are polled by LLVM's pass `place-safepoints`, run **after** the optimiser. It leaves out
loops with an unconditional call of a function that checks and those for which scalar evolution
finds at most 2^32 iterations. Vectorised and unrolled loops are polled once per round. The poll compares the
stack pointer with the guard, like the prologue, one operation for the processor; `rt_poll` preserves all
registers, including wide vectors if the program uses them, so that loops keep
their values there. `matmul` does not get slower.

Functions without calls of others that check have no check themselves (03, `Emit::drop_checks`). What they can need
fits below the guard.

Consequences:

- Goroutines stop only in calls of `__morestack`, `rt_poll`, `gopark` and the like. All of their
  registers are then on their stack: no signal contexts, no red zones.
- A world that is stopped has no thread inside of `malloc`, except in C code and in threads
  without a P, which go on. So the collector and tracebacks may use Rust's collections.
- A single huge `memmove` or a loop of 2^32 short iterations delays a collection.

### Stacks

All stacks are in one `MAP_NORESERVE` mapping without guard pages, so
`vm.max_map_count` does not matter. The first 64k goroutines get 256 MB of address space each,
later ones 16 MB, which leaves room for 3 million. gc allows 1 GB: a program that recurses
deeper than the reservation overflows earlier. This deviation is accepted and the
message is the same.

Below the guard are 512 KB for code without checks: functions of `rt`, of libc, and those that LLVM
inserts. They cost address space only.

The guard is not at the real end. A new goroutine may use 64 KB, and `newstack` doubles that as
`stack.go` does. Here nothing moves, but the runtime learns which stacks became large: it returns
their memory when the goroutine has ended, and `debug.SetMaxStack` works. Stacks of dead
goroutines are kept for reuse, up to 1000 in the global list after a collection.

A parked goroutine costs one page of stack, one of page tables (no two stacks are within 2 MB) and
about 500 bytes. A million of them take 4.3 GiB of resident memory and 3.9 GiB of page
tables, against 2.6 GiB in gc. Transparent huge pages are disabled for stacks.

### System calls and C

`entersyscall` is inlined as a call of an assembly function that stores the stack pointer and
the callee-saved registers of the caller, which is therefore never inlined itself. As long
as `g.syscallsp` is set, the part of the stack above it does not change, and the collector
scans that part and the stored registers. It stays set until the goroutine has a P again.

C functions run on g0, see 05.

### Not ported

`forEachP` and the idle and fractional mark workers (M6), execution traces, CPU profiles, block and
mutex profiles, `faketime`, lock ranking, `GODEBUG=asyncpreemptoff` (there is nothing to switch off).
Goroutine profiles stop the world. **Risk R4 is open**: shared accesses of one word are still plain
LLVM accesses.

### State at the end of M5

**Checks.** The official tests of the scheduler, channels, select, semaphores, timers and crashes run with
`dyigo test runtime` (07). Without `-short`, `TestPingPongHog` fails: it compares counters of two
loops, which LLVM turns into single additions. Loops of the tests of `runtime`, `sync`, `time`,
`context`, `internal/synctest`, `os/signal`, `net` and `os/exec` with GOMAXPROCS 1, 2, 4 and 16 under
load ran for 5 to 9 minutes at a time. With `DYIGO_GCSTRESS=1`, 399 of 415 run tests from `chan`, `ken` and
part of `fixedbugs` passed; ten timed out, all with very many allocations. Four of these were run
with the prototype for 8 s as well and did not finish there, either. `ken/chan.go` took 0.2 s there and takes
13 s here, probably because the official channel code allocates closures. The others were not compared.

**Races found**, as a hint where to look for others:

- `entersyscallblock` announced the system call before it released the P, so `sysmon` took the P in
  between ("releasep: invalid p state", once in about 100 runs of the tests of `os/signal` under load).
- A thread of C code that ends after a callback still has a P: `SyscallingThread::block` must accept
  the status `Gdeadextra`.

The order of operations in `proc.go` is nearly always significant. Where `proc.rs` deviates, suspect that first.

**What keeps garbage alive** in conservative scans, found with a map from each marked object to the address
it was found at:

- vector registers with pointers of the goroutine that ran before on the thread: cleared in `rt_gogo`;
- slots of frames that are never set: `newproc1` clears the first page of a reused stack, and
  `rt_clear_stack` the area below functions that reach `runtime.GC`;
- goroutines that have done their work but not ended: `proc::settle`;
- open: results that are returned through memory, which the caller's frame keeps. This is why
  `//go:noinline` is honoured only in the runtime (`fixedbugs/issue46725.go`).

**Tried and rejected**: none of the stack layouts considered lets two goroutines share a page of page
tables, as each stack grows down from the end of its own range. Smaller ranges would do, for shallower
recursion.

**For M6.** `gc::stop_the_world` and `proc::with_stopped_world` stop the world, `Heap::mark_roots` shows the
enumeration of roots, `P::mcache` is the place of the `mcache`. Goroutines stop only at calls and polls, so a
write barrier is never interrupted. To be added: `forEachP` with `runSafePointFn` (called in
`find_runnable`, `handoffp`, `reentersyscall`), the places in `find_runnable` where the oracle looks for mark
workers, suspending single goroutines (`suspendG`; the bit `Gscan` is in use for system calls only),
and the world need not be stopped for `free_stacks`. Writes of pointers by `rt` (`strings.rs`, `gc.rs`,
`panic.rs`) and the empty barriers in `overlay/runtime/runtime2_dyigo.go` need barriers.

## Runtime services

- **Maps**: the oracle's `internal/runtime/maps`.
- **Finalizers, cleanups, weak pointers**: a table of objects with such specials,
  examined after marking. One system goroutine runs finalizers and cleanups.
- **Signals** have the default actions of the oracle's table. `AllThreadsSyscall` stops the world and
  interrupts each thread with SIGURG.
- **Tracebacks** walk saved frame pointers (`symtab.rs`). For those of all goroutines the world is
  stopped, or frozen as in the oracle if the program is ending.

Signals, `GODEBUG`, crash output, `exit` codes (2 for a panic) and the exact text
of runtime errors follow the oracle; tests compare them.

## Collector, generation 1

Stop-the-world mark and sweep. The heap uses size classes and is scanned
conservatively except for objects allocated as pointer-free.

- The goroutine whose allocation reaches the goal collects, on its g0. As in the oracle it must
  hold no locks; others wait for the semaphore `gcsema` and then find that it is done.
- Small objects are allocated without a lock: each P owns a span per size class. A
  collection takes the spans away.
- Free memory beyond what is used until the next collection is returned to the
  system. `GOMEMLIMIT` lowers the goal, but there is no pacer.
- Conservative scanning sees variables that are dead. Programs that call `runtime.GC`
  often depend on the contrary, so functions from which it is reached by static calls
  keep their variables in memory and clear the dead ones before the call
  (`crates/emit/src/liveness.rs`). `runtime.GC` also waits until other goroutines that run or
  could run have blocked, ended or computed for 100 us, but not for more than 50 ms. Temporaries that LLVM spills can still keep objects alive.

### Roots

A conservative scan is only sound if it covers everything. `proc.rs` provides the enumeration, which
the collector of M6 will use, too:

- the data segments of the program;
- all Ps (timers, sudogs), Ms and Gs, as a whole;
- the stack of each goroutine from `syscallsp` if that is set, else from `sched.sp`;
- the list of finalizers to run and the payloads of specials.

Stacks of g0 are not scanned: a P does not stop in the middle of something that runs there. Go
pointers must not be in Rust heap memory.

## Collector, generation 2: the port (M6)

A port of the concurrent tri-colour collector and its allocator: `mheap`,
`mcentral`, `mcache`, size classes (`sizeclasses.go` is generated, we generate the
Rust from it), spans and heap bitmaps, work buffers, the pacer, the background
sweeper and scavenger, and the write barrier buffer. Go 1.27's default is the
Green Tea mark algorithm (`mgcmark_greenteagc.go`); the classic marker is ported
first because it is simpler, then Green Tea.

- **Write barrier**: the hybrid barrier. Generated code tests a global flag and
  calls the slow path with the old and the new value. Preemption is cooperative, so
  no goroutine stops between the test and the store. Single stores pass through
  one function in codegen. The other paths need their own barriers:
  `sync/atomic` pointer operations (`runtime/atomic_pointer.go`), bulk copies and
  clears (`copy`, `append`, `typedmemmove`, channels, reflect), and heap writes made
  by the Rust runtime.
- **Heap pointers** are precise, from the `GCData` of type descriptors.
- **Stacks** are conservative (D6), using the existing `scanConservative` logic.
  Objects they reference need no pinning because nothing moves.
- Finalizers, cleanups, weak pointers and `GOGC`/`GOMEMLIMIT` come with it.
