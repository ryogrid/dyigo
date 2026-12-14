# 04. Runtime

The runtime has two parts. The Rust crate `rt` exports C-ABI functions named `rt_*`,
called by generated code and by the second part: package `runtime` in Go, made of
the oracle's files that do not depend on its scheduler and allocator (listed in
`overlay/MANIFEST`) and of `overlay/runtime`. All panic values and messages are made
in Go. `rt` calls Go through a few hooks in the program descriptor
(`crates/lower/src/link.rs`). There are two generations of `rt` behind one interface.

## Generation 1: prototype (M1 to M4)

- **Goroutines**: one kernel thread each, on a large lazily committed `mmap`
  stack with a guard page. Overflow is detected by SIGSEGV on an alternate
  signal stack and reported as Go does. A thread whose goroutine has ended waits
  for another one, unless that was still wired to it by `LockOSThread`.
- **Channels, select**: one global lock, a wait queue per channel and a
  parking primitive per goroutine. Structure follows `chan.go`, so the port
  replaces locking rather than semantics.
- **Deadlock detection**: a count of running goroutines; when none can run and
  no timer or external wait is pending, report `all goroutines are asleep`.
- **GC**: stop-the-world mark and sweep. The heap uses size classes and is scanned
  conservatively except for objects allocated as pointer-free.
  - Threads that are parked or inside a blocking call publish their stack pointer
    and registers beforehand, count as stopped, and wait on return if a
    collection is running. They are never interrupted.
  - Other threads are stopped by a signal (`SA_RESTART | SA_ONSTACK`) whose
    handler publishes its context and waits.
  - Small objects are allocated without the lock: each goroutine owns a span per size
    class. The stop signal is put off while it takes a slot (`sched::uninterrupted`). A
    collection takes the spans away, and so does parking if there are many threads.
  - Free memory beyond what is used until the next collection is returned to the
    system. `GOMEMLIMIT` lowers the goal, but there is no pacer.
  - Conservative scanning sees variables that are dead. Programs that call `runtime.GC`
    often depend on the contrary, so functions from which it is reached by static calls
    keep their variables in memory and clear the dead ones before the call
    (`crates/emit/src/liveness.rs`). Temporaries that LLVM spills can still keep objects
    alive.
  - A thread-list lock is held across thread creation, exit and stopping.
  - While the world is stopped the collector uses only `mmap` memory and its own
    locks. It never calls `malloc`, stdio or the dynamic loader, since a stopped
    thread may hold their locks.
- **Maps**: the oracle's `internal/runtime/maps`.
- **Timers**: one heap and one system goroutine that runs expired timers. Timers
  with a channel are in the heap only while a goroutine waits on the channel, as in
  the oracle since Go 1.23.
- **Processors** exist only as numbers for `procPin`, which `sync.Pool` needs. The
  pools are cleared at the start of a collection unless a goroutine is pinned.
- **Finalizers, cleanups, weak pointers**: a table of objects with such specials,
  examined after marking. One system goroutine runs finalizers and cleanups.
- **Coroutines** (`iter.Pull`) are goroutines that hand over to each other.
- **Poller**: the oracle's `netpoll.go` and `netpoll_epoll.go`. One thread of the runtime
  waits in `epoll_wait` and wakes goroutines through semaphores.
- **Bubbles** of `testing/synctest`: a port of the counters of `synctest.go`, in
  `crates/rt/src/bubble.rs`. Each bubble has a timer heap of its own.
- **Signals** have the default actions of the oracle's table. `AllThreadsSyscall` uses the
  signal that stops threads.

### Roots

A conservative scan is only sound if it covers everything:

- the data segments of the program;
- each stack from its top down to SP, **plus the 128-byte red zone below SP**;
- general **and vector registers** (LLVM moves pairs of pointers through `xmm`), from
  the signal context or the published save area;
- the heap of timers, the list of finalizers to run and the payloads of specials;
- Go pointers owned by the runtime. Rust heap memory is not scanned, so wait
  queues, defer records and map tables live in GC memory or on scanned stacks. This
  includes short windows: a closure whose only copy was in a goroutine record not
  yet registered was once collected before it ran.

## Generation 2: the port (M5, M6)

### Order of the two ports

After M5 the prototype collector runs on the new scheduler. To make that a
defined state, M5 begins with an interface for stopping the world and enumerating
roots (Ms, parked goroutines with their saved registers, stacks), used by both
collectors.

### Scheduler

A port of `proc.go`: G, M and P, per-P run queues with work stealing, the global
queue, spinning Ms, `sysmon`, `entersyscall`/`exitsyscall` with P hand-off, and
`netpoll` with epoll. Timers (`time.go`), `sema.go`, `chan.go` and `select.go`
follow with their per-object locks and sudogs. Names are kept, so that the Rust
can be read beside the Go.

Differences forced by LLVM and Rust:

| Go runtime | dyigo |
|---|---|
| `g` in a register | `g` in TLS, obtained only through an opaque assembly function. LLVM caches thread-local *addresses* across calls that switch threads, in Rust code as well as in generated code |
| `gogo`/`mcall` in Plan 9 assembly | Small `global_asm!` routines saving callee-saved registers |
| Copying stacks | Contiguous reserved stacks, see below |
| `//go:nosplit`, `//go:systemstack` | `rt_*` entries that need more than the guard slack switch to the M's system stack through an assembly thunk |
| Asynchronous preemption by signal | **Cooperative**: polls at function entry and on loop back-edges. gc can mark instruction ranges as unsafe points (write barriers, for instance); LLVM cannot. `sysmon` requests preemption by poisoning the stack guard |
| `getg()` in signal handlers | TLS, with a check for foreign threads |

### Stacks

All stacks come from one `MAP_NORESERVE` mapping, so there is no guard mapping per
goroutine and `vm.max_map_count` does not matter. Pages are committed by first
use; a freed stack is returned with `MADV_DONTNEED` beyond its first pages.

The function prologue compares the stack pointer with `g.stackguard`, which lies
above the real end by a slack covering leaf functions and short runtime calls.
Functions with frames larger than the slack check their own size too. One
comparison thus serves overflow detection and preemption, as in gc.

The first 64k goroutines get 256 MB of address space each, later ones 16 MB,
which leaves room for millions in 47 bits. gc allows 1 GB: a program that recurses
deeper than the reservation overflows earlier. This deviation is accepted and
the message is the same. The minimum cost is one page per goroutine instead of
2 KB.

### Garbage collector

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

### Global state

Signals, `GODEBUG`, crash output, `exit` codes (2 for a panic) and the exact text
of runtime errors follow the oracle from the prototype on; tests compare them.
