# O4.8 Compatibility items

Status: reviewed (corrections of the review are in, see "Review" at the end). A to E built; F to H assessed only. Item 8 of "O4" in TODO.md. Each item says what differs from gc today, how it was checked, and what to
build. Items A to E are to be built now, in this order. F to H are larger and only assessed; each needs a design of its own.

## A. recover through method values, method expressions and promoted interface methods

**Now.** A deferred call can recover if the deferred function itself calls `recover`, or if a wrapper passes the right on
(`Func::wrapper_of`, `rt_defer_forward`). Functions that stand between the deferred call and the method do not forward if their
callee is dynamic (`Callee::Method`), or if they are the closures of method values. These are:
- the closure `T.M-fm` that `Lower::method_value` makes;
- the `I.M$direct` functions for method expressions of interfaces (`make_direct_method` in crates/lower/src/types.rs);
- the `$iface` wrappers of itabs whose method is promoted from an embedded interface (`wrapper` there).

Checked against gc. These recover with both:
- `defer v.M()`, `defer p.M()`, `defer T.M(v)`, `defer (*T).M(p)`;
- `defer i.M()` for a method that is not promoted from an embedded interface.

These do not recover with dyigo, but do with gc:
- `f := v.M; defer f()`;
- `m := i.M; defer m()`;
- `m := I.M; defer m(v)`;
- with `type S struct{ I }`: `var j J = S{...}; defer j.M()`, `f := s.M; defer f()` and `m := S.M; defer m(s)`.

**Build.**
1. **The statement.** A TIR statement `Stmt::Forward { wrapper: FuncId, callee: Callee }`. The three kinds of functions above
   contain it before their call, whenever the callee is not static. A static callee keeps using `wrapper_of`.
   - `wrapper` names the function that forwards, not "self": a closure inlined elsewhere must still forward under its own
     identity, which the deferred thunk armed.
   - Emit lowers it to `rt_defer_forward(wrapper, code)`, with the code pointer from `self.callee(c)` as `DeferCallee` gets it:
     the itab's word for interface methods. Method values never reach func values.
2. **Which functions may recover** (crates/emit/defers.rs). The analysis counts a function with `Forward` as a wrapper of the
   possible targets of its callee: `targets` for known types, and the method set of an interface by name and signature.
   - `methods` and `values` are built from `recovers()`, which now depends on them, so the analysis iterates to a fixpoint.
   - `Forward` is dropped when no target can recover, as `DeferCallee` is.
3. **The inliner** (crates/inline lib.rs and devirt.rs). Functions with `Forward` may be inlined, since the statement names its
   wrapper. Devirtualisation that rewrites the call rewrites the callee of `Forward` the same way, as it would make the forward
   static.

**Check.** All forms above in tests/diff/defers.go, compared with gc, also with `DYIGO_GCSTRESS=1`; goopg the same instructions.

## B. `print` and `g.writebuf`

**Now.** gc's `print` (gwrite in print.go) appends to `getg().writebuf` instead of writing to standard error when it is set and the M
is not dying. dyigo's printing (crates/rt/src/print.rs) always writes to standard error. Only runtime tests set it (export_test.go,
export_debuglog_test.go).

**Build.** Do the same in the Rust functions of `print`/`println`: the same check, and a copy into the slice up to its capacity.
gc's `gwrite` also keeps the text for a panic message (`recordForPanic`); mirror that if the panic code needs it.

**Check.** The runtime tests that use it (the ratchet will show which pass).

## C. Inlined calls in heap profiles

**Now.** Checked: a program whose allocation sits in an inlined function gives the same frames from `runtime.MemProfile` and
`CallersFrames` as gc, including the inlined function. **Nothing to build.** Close the item.

## D. CPU profiles

**Now.** `runtime.SetCPUProfileRate` throws "CPU profiles are not implemented". So `pprof.StartCPUProfile`, `go test -cpuprofile`
and net/http/pprof's `/debug/pprof/profile` kill the program. This is the most visible incompatibility of the list.

**Build.**
1. **The official parts.**
   - `profbuf.go` joins the files of package runtime that are taken unchanged (overlay/MANIFEST).
   - `cpuprof.go` is overlaid (`cpuprof_dyigo.go`, next to the current stubs of mprof_dyigo.go), because its `readProfile` and the
     stop path change; `SetCPUProfileRate` keeps the official logic.
2. **The timers.** A timer per thread, `timer_create(CLOCK_THREAD_CPUTIME_ID)` with `SIGEV_THREAD_ID`, on each M while profiling
   is on, as gc's `setThreadCPUProfiler` does; Ms check the rate in `execute`, as gc does.
   - `setitimer` alone loses samples when several threads are busy (golang issue 35057; `TestCPUProfileMultithreadMagnitude`).
   - Threads of C code that never run Go get no timer, as in gc.
3. **The signal.** A handler of SIGPROF, installed for good at start with `SA_RESTART`. It ignores the signal when the rate is
   0, so a signal still pending after the stop does nothing; `signal.Notify(SIGPROF)` keeps working. It does not lock, allocate
   or read the debug information. From the signal context it takes `pc` and `rbp`, and from TLS the current `g`:
   - **rbp within the stack of `g`** (`[g.stack.lo, stack::top(g))`; bounds and monotony are checked by `symtab::walk`): it walks
     the frame pointers. This also covers Rust code of the runtime that runs on a goroutine's stack. The first frame is marked
     as interrupted (`trap`), the others as return addresses.
   - **g in a call to C** (`m.incgo`): the C frames, if SetCgoTraceback gave a traceback function (called with the signal
     context), then the goroutine's Go frames from `syscallpc` and `syscallbp`, as gc does.
   - **Otherwise** (g0, a thread without g, C code alone): the pc and a pseudo-frame, as gc's `_System` and `_ExternalCode`.

   The C frames of callbacks are taken in the handler, since `g.callback` changes before the reader runs.
4. **The ring.**
   - **Concurrency.** A bounded queue for many writers and one reader, with a sequence number per slot (Vyukov's), so that the
     reader never takes a half-written slot.
   - **Labels.** The slots, including the labels pointer (typed `unsafe.Pointer`, `g.labels` of the goroutine), live in a Go
     global, so the collector scans them. The reader clears each slot after use, so that each store of a tag overwrites nil, as
     gc's argument for doing without write barriers requires.
   - **Overflow.** A full ring counts lost samples, reported as a record of their own, as gc's `lostAtomic`.
   - **Sessions.** A generation number discards what an earlier session left.
5. **The reader.** `profBuf` allows one writer at a time, so its writes all happen under `cpuprof.lock`: the header written by
   `SetCPUProfileRate`, the drains of the ring, and on stop the last drain, `addExtra` and `close`.
   - **Stopping.** Stop the timers, wait until handlers that are running have finished (a counter, like gc's
     `prof.signalLock`), drain, then `addExtra` and `close`.
   - **Converting.** The drain turns the physical frames into the virtual addresses that `runtime.Callers` gives
     (`symtab::collect_pcs`, inlined calls included).
   - **Blocking.** `readProfile` blocks as on Linux with gc: it loops, draining and reading without blocking, until there is data
     or eof. The handler wakes it with a futex when the ring is half full; it also wakes every 100 ms.
6. **Interrupted calls.** With `SA_RESTART`, most system calls go on, but `epoll_wait`, `nanosleep` and C code can still see
   `EINTR`; netpoll and the sleeps of the runtime retry.

**Check.**
- `pprof.StartCPUProfile` on a CPU-bound program: the top functions agree with `perf`.
- runtime/pprof's tests `TestCPUProfile*` (with `TestCPUProfileMultithreadMagnitude`), `TestCPUProfileLabel` and
  `TestCPUProfileInlining`; `go tool pprof` reads the file.
- The cgo tests that need CPU profiles (`TestCgoPprof*`, `TestCgoCCodeSIGPROF`).
- No cost when off: goopg the same.

## E. Contention of the runtime's locks in the mutex profile

**Now.**
- **What gc does.** It records time that threads wait for locks of the runtime in the mutex profile, under
  `runtime._LostContendedRuntimeLock`, or with stacks under `GODEBUG=runtimecontentionstacks=1`. It also reports
  `/sync/mutex/wait/total:seconds` in runtime/metrics, including these locks.
- **gc's code.** On Linux the mutex is `lock_spinbit.go`, where the unlocker is blamed: `recordUnlock` in `unlock2Wake` uses the
  waiters' `startTicks`.
- **dyigo.** Its locks (crates/rt/src/lock.rs, futexes) record nothing.
- **The test.** `TestRuntimeLockMetricsAndProfile` in runtime.

**Build.**
1. **The wait time** for `/sync/mutex/wait/total`: measured on the waiter's side for every wait, independent of the profile rate.
   This is cheap, and only on the slow path.
2. **The profile.** Waiters store when they started waiting. The unlocker that wakes them records the delay, as
   `unlock2Wake` does, through the official `mLockProfile` (mprof.go).
3. **What mLockProfile needs.** It needs a working `captureStack` (now a no-op in mprof_dyigo.go, so `haveStack` is never set). It
   also needs a check of `m.locks` that matches lock.rs, which counts one per lock where gc counts `mutexMLocksDelta` (16). Both
   go into the overlay.

**Check.** `TestRuntimeLockMetricsAndProfile`; goopg the same.

## F. The execution tracer (assessed, not built)

**Size.** `runtime/trace` needs the runtime to emit trace events at every scheduler transition, about 60 kinds, from
`traceruntime.go`, `tracestatus.go` and others, in the v2 format with generations and stack tables. In dyigo the scheduler is
Rust (proc.rs), so each event site is a call to write, and the official writer code (`tracebuf.go`, `tracestack.go`, ...) would
have to run with Rust's scheduler state. An estimate is several thousand lines.

**Recommendation.** A design of its own after D, which provides the signal-safe stack collection that the tracer's stacks need too.
Until then `trace.Start` returns the error it returns now.

## G. `-buildmode=c-archive` and `c-shared` (assessed, not built)

**Size.**
- An entry for library loading (`_rt0_amd64_lib`): the runtime starts on a thread of its own, and the exported functions wait
  for it (`_cgo_wait_runtime_init_done`, which exists).
- The signal rules for programs whose `main` is not Go (`isarchive`/`islibrary` in signal_unix.go). A handles them in part.
- Position-independent code for c-shared, and the linker output (`ar` or `-shared`), with the generated header.

**Recommendation.** A design of its own after D and E.

## H. DWARF for debuggers (assessed, not built)

**Now.** Executables have DWARF for lines, functions, inlined calls and frames (`.debug_frame` entries from LLVM), which the runtime
itself uses. They have no variables, no types and no `.debug_gdb_scripts`. gdb shows lines and backtraces;
`print x` and Delve's goroutine views do not work.

**Recommendation.** Variables and types from TIR through LLVM's debug-info metadata (`DILocalVariable`, `DIBasicType`,
`DICompositeType`) are a project of their own. Delve also expects gc's runtime structures (`runtime.g`, `allgs`) by name and layout,
which differ here.

## Review

An agent reviewed the first version. Its corrections are in:
- **A.** Two places were missed: the `$direct` functions of interface method expressions and the `$iface` wrappers of promoted
  methods, so `defer j.M()` with an embedded interface fails as well. Also added: the fixpoint, `Forward` naming its wrapper, and
  the inliner.
- **D.**
  - profBuf has one writer, hence the lock and the stopping sequence.
  - `readProfile` must block, since pprof relies on it on Linux; the handler wakes the reader with a futex.
  - The handler is installed for good, with `SA_RESTART`.
  - It walks Rust frames on goroutine stacks and the Go frames of a goroutine in a call to C.
  - Also: the trap flag, a queue with sequence numbers, labels cleared by the reader, lost samples as their own record, timers
    per thread instead of `setitimer`, and cpuprof.go overlaid rather than taken unchanged.
- **E.** gc's code is `lock_spinbit.go`, which blames the unlocker. `captureStack` and the check of `m.locks` need changes.
- **H.** Go functions do have `.debug_frame` entries.
