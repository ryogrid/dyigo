# 04. Runtime

The runtime has two parts. The Rust crate `rt` exports C-ABI functions named `rt_*`,
called by generated code and by the second part: package `runtime` in Go, made of
files of the oracle (listed in `overlay/MANIFEST`) and of `overlay/runtime`. All panic
values and messages are made in Go. `rt` calls Go through a few hooks in the program
descriptor (`crates/lower/src/link.rs`).

The scheduler is a port of the oracle's in Rust (M5). The allocator and the collector are the oracle's
own files, compiled like the rest of `runtime` (M6).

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

`g`, `m`, `p` and `sched` are Rust structures. Their first parts are declared in Go as well
(`overlay/runtime/runtime2_dyigo.go`), and the program compares the offsets when it starts. `p` and `sched` have room
for fields that only Go code uses (`mcache`, `gcw`). They are not in memory that the collector manages; it scans them
as roots. Rust code that stores a pointer to the heap in them calls `gc::shade`.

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
fits below the guard. They are marked `gc-leaf-function`, and so are calls of functions not known, through func values
and interfaces: for the pass these do not count as calls that check, so a loop with no others gets a poll.

Consequences:

- Goroutines stop only in calls of `__morestack`, `rt_poll`, `gopark` and the like. All of their
  registers are then on their stack: no signal contexts, no red zones.
- A world that is stopped has no thread inside of `malloc`, except in C code and in threads
  without a P, which go on. So the collector and tracebacks may use Rust's collections.
- A single huge `memmove` or a loop of 2^32 short iterations delays a collection.

### Stacks

All stacks are in one `MAP_NORESERVE` mapping without guard pages, so `vm.max_map_count` does not matter
(`crates/rt/src/stack.rs`; the analysis is in analysis/reduce-goroutine-stack, option O3).

**Slots.** Each goroutine has a slot of 512 KB, four in each 2 MB window, so that they share its page of page tables:
about 1 KB of page tables per goroutine instead of 5. The goroutine with index `i` in `allgs` keeps slot `i` for ever.
The guard is not at the real end. A new goroutine may use 64 KB, and `newstack` doubles that as `stack.go` does, up to
256 KB. The other 256 KB below are for code without checks: functions of `rt`, of libc, and those that LLVM inserts.
Nothing moves, but the runtime learns which stacks became large: it returns their memory when the goroutine has ended,
and `debug.SetMaxStack` works. Stacks of dead goroutines are kept for reuse, up to 1000 in the global list after a
collection.

**Overflow segments.** A function whose frame does not fit into the slot any more runs on an overflow segment of
256 MB (16 MB after the first 64k), as with segmented stacks. LLVM's split-stack prologue follows that ABI: `__morestack`
gets the size of the frame in r10 and the size of the arguments on the stack in r11. When `newstack` decides to
switch, it returns the top of the segment. `__morestack` then:
1. copies the arguments there;
2. stores the address of the frame record that it made in the slot in `G::seg_ret`;
3. jumps to the body with a return address that leads to `rt_unsplit`.

`rt_unsplit` switches back and returns to the caller with the results in their registers.

The segment stays with the goroutine until it ends, so a call that crosses the boundary again and again costs a switch,
about 7 ns, but no allocation. All segments are below all slots, so frames made later are always at lower addresses,
as on one stack. `panic.rs` (younger callbacks and panics) and `symtab.rs` (walks over frame pointers) rely on that.

Parts that know about the two ranges:
- the collector scans `[seg_ret, slot top)` as well (`rt_stack_base`);
- walks may go up to the top of the slot;
- a recovery into a frame in the slot goes back there first (`stack::resume`);
- when a goroutine ends, its segment goes back to a free list, `stack::release`.

Only `__morestack` switches. `rt_poll` and the morestack of Go assembly cannot, as they are not at the beginning of a
function. If such a caller finds the slot full, it may use half of the slack.

**Shrinking.** At collections, `scanstack` calls `stack::rt_shrink_stack` for stopped goroutines that are not in a
system call, as gc's `shrinkstack` does. It acts if the goroutine has not run since the previous collection
(`G::runs`), its stack had grown beyond 64 KB, and less than a quarter of it is in use. It then:
- gives back with `madvise` everything below 16 KB under the stack pointer;
- gives back the segment, if the goroutine has left it;
- lowers `stack_size` to twice what is in use.

Nothing moves; pages are read as zeros when they are used again. `GODEBUG=gcshrinkstackoff=1` turns it off.

A parked goroutine costs one page of stack, about 1 KB of page tables and about 500 bytes. 100 000 of them take
470 MB of resident memory and 100 MB of page tables, against 270 MB and 0.5 MB in gc. Transparent huge pages are
disabled for stacks.

### System calls and C

`entersyscall` is inlined as a call of an assembly function that stores the stack pointer and
the callee-saved registers of the caller, which is therefore never inlined itself. As long
as `g.syscallsp` is set, the part of the stack above it does not change, and the collector
scans that part and the stored registers. It stays set until the goroutine has a P again.

C functions run on g0, see 05.

### Not ported

Execution traces, CPU profiles, contention of locks of the runtime in mutex profiles, `faketime`, lock ranking, `GODEBUG=asyncpreemptoff` (there is nothing to switch off).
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

**Tried and rejected** at first: none of the stack layouts considered let two goroutines share a page of page
tables, as each stack grows down from the end of its own range. Smaller ranges would do, for shallower
recursion. That is now done, with overflow segments for deeper recursion (above).

## Runtime services

- **Maps**: the oracle's `internal/runtime/maps`.
- **Finalizers, cleanups, weak pointers, memory profiles**: the oracle's files. Only the call of a finalizer differs,
  as there is no `reflectcall`.
- **Signals** have the default actions of the oracle's table. `AllThreadsSyscall` stops the world and
  interrupts each thread with SIGURG.
- **Tracebacks** walk saved frame pointers (`symtab.rs`). For those of all goroutines the world is
  stopped, or frozen as in the oracle if the program is ending.

Signals, `GODEBUG`, crash output, `exit` codes (2 for a panic) and the exact text
of runtime errors follow the oracle; tests compare them.

## Allocator and collector

### The decision: compile the official files

`malloc.go`, `mheap.go`, `mgc.go`, `mgcmark_greenteagc.go`, `mgcpacer.go`, `mgcscavenge.go`, `mbitmap.go`, `mstats.go`, `mfinal.go`
and the others, about 30 files, are in `overlay/MANIFEST` and compiled **unchanged**. A port to Rust was the alternative:

| | Official files | Port to Rust |
|---|---|---|
| Logic | Identical by construction: size classes, pacer, Green Tea, all constants and messages | 15,000 lines to translate, each a chance for an error that shows as corruption much later |
| New versions | Change with the oracle | Translated again |
| What they need | Functions of the scheduler (below), types that are not in the heap, no allocation in closures for `systemstack`, no polls in loops of the runtime, typed allocation, masks for variables | The same roots and barriers, and a way to call it from generated code |
| Speed | LLVM compiles the same source as gc; with the allocator and its callers in one module it is inlined better than by gc (see the measurements) | Similar; calls from Go could not be inlined |
| Without a P | The code is written for that where it is needed (`//go:nowritebarrierrec`) | Safe by construction |

The argument of D2 against compiling package `runtime` was about stack maps and Plan 9 assembly. The allocator and
the collector touch these only where stacks are scanned, and there `overlay/runtime/gc_dyigo.go` replaces one function.

What connects the two sides is in `overlay/runtime/proc_gc_dyigo.go`: functions of `proc.rs` that the collector calls
(`stopTheWorldWithSema`, `forEachP`, `ready`, `injectglist`), and those that `proc.rs` calls through `Hooks`
(`findRunnableGCWorker`, idle workers, `mcache.prepareForSweep` in `acquirep`, waking of finalizers and of the scavenger).
Variables that both use, such as `sched`, `allp`, `gomaxprocs` and `writeBarrier`, are defined in Rust; Go declares them with
`//go:cgo_import_static`.

The compiler knows about package `runtime` that

- types that contain `sys.NotInHeap` are not in the heap, so pointers to them are no pointers (`Types::not_in_heap`);
- loops are not polled, also in `internal/runtime/*`: as in the oracle, only function calls are places where the runtime is
  preempted (`isAsyncSafePoint`);
- internal functions do not check for nil pointers: a fault is as good;
- the files of `units::MEMORY` form one module;
- variables have masks with their pointers (`@go.roots`), of which the program makes `gcdatamask` when it starts;
- `go` statements start system goroutines.

### Allocation

Generated code calls the same functions as that of gc: `newobject`, for sizes up to 80 bytes the functions of
`malloc_generated.go`, and `makeslice`, `growslice`, `concatstring2`, `convT64` and so on. Types need no descriptor just
because they are allocated: the allocator gets an `abi.Type` with nothing but size and pointers (`gc_type` in
`crates/emit/src/barrier.rs`), which closures have, too.

### Write barriers

The hybrid barrier of the oracle. A store of pointers to memory that is not in the frame of the function tests
`writeBarrier.enabled` first, by one comparison with memory and a branch as in gc, and remembers the new and the old
pointers in the buffer of the P (`rt_gcwb1`, `rt_gcwb2`). Values with more than four pointers call `wbMove`. In a new object, the
old value is known to be nil. Since goroutines are preempted at calls and polls only, which are inserted after the
optimiser, the flag cannot change between the test and the store; the test is inline assembly, so that LLVM does
not move it out of loops.

`copy`, `append`, `clear`, channels, maps, reflect and atomic operations use the functions of `mbarrier.go` and `atomic_pointer.go`.
`sendDirect` reads the old contents of the slot it writes on the stack of another goroutine, so such slots are cleared
before (as by gc).

### Deviations from the oracle

| Deviation | Reason |
|---|---|
| Stacks are scanned conservatively, including slots that are dead or were never set (`scanstack`) | LLVM supplies no stack maps (D6). Objects can live longer than with gc, see above |
| The structures of G, M and P are roots: those of P and M as the job that frees stacks in the oracle, that of G with its stack | They are Rust structures outside of the heap |
| `suspendG` repeats its request every 100 us instead of sending a signal | Preemption is cooperative, and the guard of the thread can be overwritten in a race |
| The size of stacks, which the pacer uses as a limit for the work to expect, is 2 KB for a goroutine, and the real size once it is larger than 64 KB | Stacks are reservations whose use is not known. The work that is done is counted exactly |
| Stacks are not in spans. `StackInuse` is an estimate of 8 KB per stack; `startingStackSize` is constant | They are not allocated from the heap and do not move |
| `runtime.GC` first waits until goroutines that run or could run have blocked, ended or computed for 100 us, at most 50 ms (`rt_settle`), and clears the stack below it | Conservative scans see what they have not yet overwritten |
| `internal/runtime/gc/scan` uses the generic kernels, not those for AVX-512 | They are Plan 9 assembly. On processors without AVX-512 there is no difference |
| Heap dumps show the stack of a goroutine as one frame | There are no stack maps |

There are no deviations in sizes, limits, pacing, sweeping and scavenging.

**Addresses behind objects.** An object lives as long as an address inside of it is in a register or on a stack. gc never makes
addresses behind the end of an object; generated code does not either (an empty slice of the end keeps the base), but the
code generator of LLVM can keep only the end of an array and count up to zero. So each loop in which the goroutine can
stop uses the bases of all addresses that it computes, at the poll (`crates/llvm/src/keep.rs`). The prototype
allocated one spare byte instead, which moved objects of 16 or 32 bytes to the next size class. A risk remains in code
without loops, see R1.

### Checks

- `GODEBUG=gccheckmark=1` marks again with the world stopped at the end of each cycle, and reports objects that
  are reachable but not marked: the tri-colour invariant. Objects that only a stack refers to are passed over (`scanMarked`), as
  new frames contain old garbage.
- `DYIGO_GCSTRESS=1` starts a collection at every allocation unless one is in progress. With `GODEBUG=gcstoptheworld=1` the
  program waits for each of them.
- `GODEBUG=clobberfree=1` overwrites freed objects.
- `tests/gc/barriers.go` moves objects between holders through every kind of store while collections run, and
  `tests/gc/run.sh` runs it in these modes with 1, 2, 4 and 16 processors. Without barriers in user code (a temporary change)
  it fails within a second.
- `GODEBUG=checkfinalizers=2,gccheckmark=1` prints for each object where a pointer to it was found.

### What was found on the way

As a hint where to look for others:

- `reset` of a goroutine that ended wrote its status and `gcscandone` for a moment. With the world stopped nobody saw that.
- A P that stops or runs something else must give back the mark worker assigned to it (`releaseNextGCMarkWorker`). Otherwise
  marking waits for that worker for ever: "all goroutines are asleep", once in 100 runs.
- Uninitialised slots that receive from channels, see above: a mark bit beyond the last object of a span, reported much
  later as "sweep increased allocation count".
