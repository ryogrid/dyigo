# Reducing the memory of goroutine stacks

Status: analysis and proposal. O3 and O1 are implemented (see "Result of O3" and "Result of O1" at the end); the others are not. Date of the measurements: 2026-12-16, at
commit `1bcf467`.

dyigo cannot move a goroutine's stack (no stack maps from LLVM, and conservative scanning). So each goroutine gets a fixed
range of address space, and the stack can only grow in place. This note measures what that costs in memory compared with gc. It
then looks for ways to bring the cost down without adding real overhead to the code that runs.

## 1. How stacks work today

`crates/rt/src/stack.rs`, `design/04-runtime.md` ("Stacks"):

- **One mapping for all stacks.** One `MAP_NORESERVE` mapping holds every stack, with no guard pages between them. Goroutine
  number `i` (its index in `allgs`, kept forever) owns the range `[lo, hi)`. The first 64 Ki goroutines get 256 MiB each and
  later ones 16 MiB. The stack grows down from `hi`.
- **The guard.** The stack guard (`fs:0x70`, compared by every split-stack prologue) starts at `hi - 64 KiB`. `newstack`
  doubles the allowed size, as `stack.go` does, but nothing is copied: only the guard moves. `stack_size` records the size
  reached, which feeds `add_scannable` for the pacer.
- **Slack below the guard.** There are 512 KiB below the guard (`SLACK`) for code that never checks the guard: Rust functions
  of `rt`, libc, and helpers that LLVM inserts.
- **When memory goes back.** Memory is returned only after a goroutine has ended:
  - `shrink`, called by `gfput` when the dead G goes to a free list, drops `[hi - stack_size - SLACK, hi - 32 KiB)`, but only
    if the stack had grown beyond 64 KiB;
  - `free`, called by `rt_free_stacks` after a collection, drops `[hi - 128 KiB, hi)` (64 KiB plus an eighth of the slack). It does this only for Gs beyond
    the 1000 that the global free list keeps, and for at most 4096 per collection.
  - Pages of the slack more than 64 KiB below the guard of a stack that never grew are never returned.
- **No transparent huge pages.** THP is disabled on the mapping (`MADV_NOHUGEPAGE`).

The kernel gives memory to a stack only for pages that are touched. Each touched page stays resident until one of the
`madvise` calls above.

## 2. Measurements

Machine: AMD Ryzen 7 5700X (8 cores, 16 threads), Linux 6.18 (WSL2), 4 KiB pages. The gc binaries are built with
`GOAMD64=v3`.

### 2.1 Synthetic

[stackmem.go](stackmem.go) starts N goroutines. Each one recurses to a given depth (frames of about 100 bytes), comes back,
and parks on a channel. After two collections, the program reports how much `VmRSS` and `VmPTE` grew. `VmPTE` is the memory
of the page tables, which `VmRSS` does not include. gc starts goroutines with a stack of the average size seen so far
(`debug.adaptivestackstart = 1` in this release), at least 2 KiB (`fixedStack`).

| N | Depth reached once | gc: RSS / goroutine | dyigo: RSS / goroutine | gc: page tables | dyigo: page tables |
|---|---|---|---|---|---|
| 10 000 | 0 | 2.8 KiB | 4.7 KiB | 72 KiB | 50 208 KiB (5.0 KiB / goroutine) |
| 10 000 | 100 | 15.7 KiB | 12.7 KiB | 320 KiB | 50 248 KiB |
| 10 000 | 1000 | 66.0 KiB | 96.7 KiB | 2 524 KiB | 50 244 KiB |
| 100 000 | 0 | 2.7 KiB | 4.6 KiB | 548 KiB | 468 136 KiB (4.7 KiB / goroutine) |

Counting the page tables, a parked goroutine costs dyigo about **9.5 KiB, against 2.8 KiB with gc (3.4 times as much)**.
After a burst of deep recursion, dyigo keeps everything it touched, about 100 KiB. gc keeps 66 KiB. Its later collections
halve the stack each time less than a quarter is in use, but the memory freed that way stays resident until gc's scavenger
returns it to the system.

### 2.2 etcd

The etcd server from sweet (`target/gobench/sweetrun/work3/etcd`) was loaded with the official `benchmark` tool:
`put --conns=50 --clients=1000 --total=100000 --val-size=256`. Every 0.2 s, its `/proc/PID/status` and `smaps` were sampled.

| | Peak RSS | Page tables | Resident in the stack mapping |
|---|---|---|---|
| gc | 88–90 MiB | 0.36 MiB | (stacks are in gc's heap spans) |
| dyigo | 160–162 MiB | 9.3 MiB | 19.5 MiB |

etcd's `go_goroutines` metric, read every 0.25 s, peaked at about 1 190 goroutines in both builds. The page tables cover
every stack slot ever used, including those of dead Gs in the free lists: at 5 KiB per slot, about 1 850 slots. That is about
10.5 KiB of resident stack per slot, or 16 KiB per live goroutine. gc's stacks for the same goroutines take a few KiB each,
with adaptive starting sizes. So stacks explain roughly 10 to 15 MiB of the 72 MiB difference in RSS, plus 9 MiB of page tables
that RSS does not show.

The largest other parts of the difference have nothing to do with stacks:
- 28 MiB of the executable's DWARF, mapped and read by the symbol table (`crates/rt/src/symtab.rs`) at the first sample of the
  memory profile;
- 9 MiB of Rust heap that holds the parsed debug information.

They are handled separately: the pages of the DWARF can be given back after each lookup. In sweet's markdown, the stack
mapping of sweet's markdown benchmark holds only 128 KiB, so the 39 % higher peak RSS in the benchmark report is not mainly
about stacks.

## 3. Where the memory goes

1. **A page-table page per goroutine.**
   - The stacks are at least 16 MiB apart. So the top page of each stack lies in its own 2 MiB window, and each window needs
     its own last-level page table (4 KiB).
   - The first 64 Ki goroutines, 256 MiB apart, also share each 1 GiB middle-level table with only three others.
   - This is the 5 KiB per goroutine measured above, more than the stack itself.
   - `design/04-runtime.md` already says that none of the layouts considered lets two stacks share a page-table page.
2. **A floor of one 4 KiB page.** gc's smallest stack is 2 KiB. dyigo's smallest is one page, and two stacks cannot share a
   page.
3. **No shrinking while a goroutine lives.** A goroutine that once went deep keeps every page it touched until it ends.
   - gc's `shrinkstack` halves a stack at each collection where less than a quarter of it is in use.
   - Long-lived server goroutines (connection handlers, workers) are exactly the case where this matters.
4. **Unchecked code touches pages below the guard.** Rust code of the runtime and libc run on the goroutine's stack, and can
   touch pages in the slack. Those pages stay resident, as above. More than 64 KiB below the guard of a stack that never grew,
   they are never returned, not even when the G is freed.
5. **Page tables of dead slots.** Freed slots keep their page tables (item 1) until a new goroutine reuses them.

## 4. Constraints

- **Stacks cannot move.**
  - LLVM gives no stack maps, so pointers into a stack can be anywhere: registers, spills, the heap (escape analysis keeps
    them rare but allows them), and C code.
  - Moving a stack would need precise maps of every frame, for example from LLVM statepoints. That would rework code
    generation and the collector, which is out of scope.
- **The fast path stays as it is.**
  - The prologue check (`cmp rsp, fs:0x70; jbe`) and the loop polls must not get more expensive.
  - Anything new should run at collections, at goroutine start and exit, or on rare slow paths.
- **The memory below the stack pointer of a stopped goroutine is dead.**
  - Goroutines stop only inside calls (`__morestack`, `rt_poll`, `gopark`, …), never with a signal context on their stack
    (`design/04-runtime.md`).
  - So the red zone of a leaf function never holds live data while the goroutine is stopped. Signals run on `sigaltstack`
    (`crates/rt/src/signal.rs`). Everything that points into a stack points above its `sp`.
  - A goroutine in a system call or in C (`syscallsp != 0`) is different: its thread keeps running libc code below
    `syscallsp`.
  - The runtime writes below `rsp` on purpose: `rt_clear_below` clears 16 KiB, and `rt_clear_stack` 4 KiB. A range dropped
    just below `sp` would be faulted in again by these.

## 5. Options

### O1. Shrink in place at collections (recommended first)

When the collector scans a stopped goroutine's stack (`scanstack` in `overlay/runtime/gc_dyigo.go`), it already knows the
stack pointer `sp` and the size reached (`stack_size`). It can then do what gc's `shrinkstack` does, without copying:

- **When.** The goroutine is stopped (`_Gwaiting`, `_Grunnable`), with `syscallsp == 0`, and `stack_size > 64 KiB`. And the
  part in use, `hi - sp`, is less than a quarter of `stack_size`.
- **What.**
  - `madvise(MADV_DONTNEED)` the range from the lowest address that may have been touched (`hi - stack_size - SLACK`) up to
    `round_down(sp - 16 KiB, page)`. The 16 KiB margin covers what `rt_clear_below` writes, so that those pages are not
    faulted in again at once.
  - Set `stack_size` to the smallest power of two from 64 KiB up that is at least twice `hi - sp`, correct `add_scannable`
    by the difference, and set `stackguard0` from it, unless it holds `stackPreempt`. `rt_reset_guard`, called by suspendG, is
    the precedent for writing `stackguard0` while the goroutine is held with `_Gscan`.
  - Do all of this while `_Gscan` is held, before the goroutine is resumed. Afterwards it may grow back into the range.
  - The thread's copy of the guard (`fs:0x70`) is reloaded from `stackguard0` by the `SETG` sequence whenever the goroutine
    continues: in `rt_gogo` after the scheduler, and on the return path of `rt_systemstack` for goroutines that suspendG or a
    stopped world held. So no other thread's guard has to change.
  - A goroutine stopped inside `newstack` is fine. Its loop recomputes the guard from `stack_size` when it continues.
- **Keeping the exit-time shrink correct.** `shrink` decides from `stack_size` whether there is anything to drop. Once O1 has
  lowered `stack_size`, pages that were touched later in the slack would be missed. A separate low-water mark (the lowest
  guard ever set) fixes that, and also covers item 4 of section 3 for stacks that grew.
- **When not to.** `GODEBUG=gcshrinkstackoff=1` turns it off, as with gc. gc's other exclusions (asynchronous safe points,
  goroutines parking on a channel) exist only because gc copies stacks, and do not apply.

| Aspect | Estimate |
|---|---|
| Cost | One `madvise` for each goroutine that qualifies, at most once per collection. Goroutines whose stacks never grew past 64 KiB, the vast majority, cost one comparison. In a multithreaded process each call costs a few microseconds plus a TLB shootdown. A minimum to reclaim (for example 64 KiB) keeps such calls rare. |
| Gain | In the depth-1000 case of 2.1, from about 97 KiB to about 20 KiB per goroutine: the part in use, the 16 KiB margin, and the floor. For servers with goroutines that occasionally go deep, the gain is up to the whole burst. |
| Risk | Low. Per section 4, nothing live is below `sp - 16 KiB` of a stopped goroutine without `syscallsp`. Pages there are faulted in again as zeros when used. |
| Effort | Small: `stack.rs` (a `shrink_live` next to `shrink`, and the low-water mark), one call from `scanstack`, and accounting. |

Variant: `MADV_FREE` is cheaper, since the kernel reclaims the pages lazily. But the pages stay in RSS until memory gets
tight, so peak-RSS measurements would not improve. `MADV_DONTNEED` is the one to use here.

### O2. Return the page tables of free stack slots

A freed slot keeps its page tables: today `free` drops only `[hi - 128 KiB, hi)`.

- **The kernel.** Since Linux 6.14, with `CONFIG_PT_RECLAIM` (enabled on the measurement kernel), `MADV_DONTNEED` frees an
  empty last-level page table when one call covers the whole 2 MiB window that it maps. A test on the measurement machine
  confirmed this: 10 000 windows with one touched page each took 40 MiB of page tables. A 128 KiB `MADV_DONTNEED` in each window
  left them all. A `MADV_DONTNEED` of each whole window brought them down to 0.1 MiB.
- **The fix.** `free` would drop `[hi - 2 MiB, hi)`, which also covers the slack, instead of 128 KiB.
  - For that, `hi` must be 2 MiB-aligned. Slots are multiples of 16 MiB, but the mapping itself is only page-aligned today, so
    `init` would reserve 2 MiB more and align `BASE`.
  - The call count does not change: one `madvise` per freed G, as now.
  - Freeing more than the 4096 Gs per collection that `rt_free_stacks` frees now is a separate choice.
  - Upper-level tables (one middle-level page per 1 GiB, shared by four of the 256 MiB slots) are not reclaimed.
- **Older kernels.** These would need `mmap(MAP_FIXED | MAP_NORESERVE)` over the window. That splits the mapping into
  separate VMAs, and the new part loses `MADV_DONTDUMP` and `MADV_NOHUGEPAGE`, so it cannot merge back. Thousands of freed slots
  could then reach `vm.max_map_count`, which does not matter today. Not worth it; on such kernels O2 does nothing.
- **Gain.** After a spike of goroutines, the slots of dead ones stop costing 4 KiB of page table each (4 GiB for 1 M). In etcd,
  the roughly 660 slots of dead Gs (1 850 slots less 1 190 live goroutines) hold about 3 MiB.
- **Effort.** A one-line change of the range, plus a test with `VmPTE`.

### O3. Dense slots for new goroutines, with segmented overflow

This is the only option that removes the per-goroutine page table of live goroutines (item 1 of section 3), the largest part
for programs with many shallow goroutines.

- **The layout.** Put new goroutines in *small slots*: for example 256 KiB, so that 8 slots share a 2 MiB window and its page
  table. Page tables then cost about 0.6 KiB per goroutine instead of 5. For 1 M goroutines that is about 0.6 GiB instead of
  3.9 GiB.
- **The overflow.** A stack that outgrows its small slot cannot move. It has to continue elsewhere, as a **segmented stack**.
  LLVM's `split-stack` prologue already follows the segmented-stack ABI: `__morestack` receives the frame size in `r10` and
  the size of the stack arguments in `r11`. A real `__morestack` then:
  1. takes an overflow segment for the G (a large slot from today's pool, kept for the G's lifetime);
  2. copies the stack arguments into it;
  3. switches `rsp` and the guard, and calls the rest of the function;
  4. switches back on return.
- **Hot splits.** A call that repeatedly crosses the segment boundary pays for the switch every time. This is why gc
  abandoned segmented stacks. Two things limit it here:
  - the segment is never freed while the G lives, so a crossing costs a switch (tens of nanoseconds) but never an allocation.
    A long-lived goroutine that has already overflowed keeps paying for its crossings, though;
  - the runtime learns per `go` statement (the function a goroutine starts with) whether its goroutines overflowed. Later
    goroutines from such a site start in a large slot. So in a steady state, crossings happen only for the first goroutines of
    a site.
- **The slack below the guard has to shrink.** 512 KiB of unchecked room does not fit in a 256 KiB slot. The runtime's Rust
  paths that can be deep (tracebacks and symbolization, printing, panics) would move to g0 with `systemstack`, as gc runs
  them. The remaining unchecked depth then has to be measured and bounded, for example to 32 KiB with a margin.

Everything that assumes one contiguous range per goroutine has to learn about segments:

| Part | Change |
|---|---|
| Stack scanning | Scan each segment between its saved `sp` and its top. |
| Tracebacks | The frame-pointer chain crosses segments unchanged, but bounds checks must accept every segment. |
| `stack::contains` | Must accept every segment. |
| `panic` / `recover` (`rt_checkpoint`) | Resuming into an older segment must restore that segment's guard and bounds. |
| `syscallsp`, cgo callbacks, `runtime.Stack`, `debug.SetMaxStack` accounting | Must handle more than one segment. |
| `rt_clear_below`, `rt_clear_stack` | They write up to 16 KiB below `rsp`. Without guard pages, near the bottom of a dense slot they would corrupt the next slot. |
| libc on the goroutine stack (the resolver, `printf`), Go assembly, nosplit chains | Their depth is hard to bound; they may have to move to g0. |
| Uses of `gp.stack.lo` and `gp.stack.hi` in the overlay (traceback bounds, the guard) | Must use the current segment. |
| Functions whose frame is larger than a segment | Need a segment of their size. |

| Aspect | Estimate |
|---|---|
| Fast-path cost | None: the prologue and polls are unchanged. |
| Overflow cost | Tens of nanoseconds per crossing, only in goroutines that overflowed, and rare once the sites have been learnt. |
| Gain | About 4.4 KiB per live goroutine (about 9 MiB in etcd's case; 3.3 GiB for 1 M goroutines). |
| Risk | Medium to high. Many places assume one contiguous stack; the unchecked-code bound needs care. |
| Effort | Large: rt (stack, proc, symtab, panic), the `__morestack` assembly, the overlay's `scanstack`, and tests for each of these. |

### O4. Smaller floor

One 4 KiB page per stack cannot be split without two stacks sharing a page, and stacks that grow down from different tops
cannot do that. This floor (item 2) is accepted. Combined with O3, a parked goroutine would cost about 4.7 + 0.6 KiB against
gc's 2.8 KiB.

### O5. Touch fewer pages from unchecked code

Moving the deep Rust paths to g0, which O3 needs anyway, also keeps them from touching (and keeping resident) pages below the
guard of ordinary goroutines. It is worth doing on its own as part of O1: the shrink there frees such pages, and they would
otherwise be touched again.

### Rejected

- **Moving stacks.** Needs precise stack maps (LLVM statepoints for all generated code, and no C code holding stack
  pointers). This is the gc design, not reachable incrementally.
- **Remapping pages to a new address (`mremap`).** The addresses change, which is the same problem as moving.
- **Smaller fixed ranges for all goroutines**, without overflow. This reduces address space but not page tables (stacks must
  share a 2 MiB window for that). It also limits recursion depth for everyone.
- **Transparent huge pages for stacks.** A 2 MiB page per stack is far worse.

## 6. Recommendation and plan

| Phase | Work | Expected effect | Overhead |
|---|---|---|---|
| 1 | O1 shrink in place, O2 whole-window `madvise` for freed slots, O5 for the obvious deep Rust paths | Burst-then-idle goroutines drop to near their floor. Spikes of goroutines stop costing page tables forever. | One `madvise` per qualifying goroutine per collection. Nothing on the fast path. |
| 2 | Re-measure etcd, the synthetic table, and sweet's peak RSS. Decide on O3 from the share of page tables in programs with many goroutines. | — | — |
| 3 (if justified) | O3 dense slots with segmented overflow and per-site learning | Page tables per goroutine from about 5 KiB to about 0.6 KiB | None on the fast path; crossings in overflowed goroutines |

**Checks for each phase:**
- `target/ck2.sh`: the testdir ratchet, cargo tests, the std ratchet, gc's run tests, and the GC stress run;
- `dyigo test runtime`, which runs the tests of stacks, `debug.SetMaxStack` and the crash tests;
- [stackmem.go](stackmem.go) and the etcd measurement above;
- goopg's `ipt.sh`, where instructions per transaction must not change by more than the noise (about 0.5 %).

For phase 3, add tests of:
- deep recursion across segment boundaries, including panics and recovers across them;
- callbacks from C into a goroutine that is in an overflow segment;
- tracebacks and `runtime.Stack` across segments.

## Reproducing

```sh
# synthetic: N goroutines, recursion depth
target/release/dyigo build -o /tmp/st analysis/reduce-goroutine-stack/stackmem.go && /tmp/st 10000 1000
GOAMD64=v3 go build -o /tmp/st-gc analysis/reduce-goroutine-stack/stackmem.go && /tmp/st-gc 10000 1000
# etcd: start the server built by sweet (target/gobench/sweetrun/work3/etcd/<config>/bin/etcd) on a temporary data
# directory, then run its benchmark tool:
benchmark --endpoints=127.0.0.1:23790 --conns=50 --clients=1000 put --key-size=8 --total=100000 --val-size=256
# and sample VmRSS and VmPTE in /proc/PID/status, and the Rss of the 64 TiB mapping in /proc/PID/smaps
```

## Result of O3

Implemented as described in section 5, with slots of 512 KiB (four per 2 MiB window, 256 KiB of slack below the guard) and
overflow segments of 256 MiB (16 MiB after the first 64 Ki) below all slots. Details are in design/04-runtime.md ("Stacks").

| stackmem | RSS / goroutine | Page tables / goroutine |
|---|---|---|
| 100 000 goroutines, depth 0: before | 4.6 KiB | 4.7 KiB |
| after O3 | 4.7 KiB | 1.0 KiB |
| gc | 2.7 KiB | 0.005 KiB |

- **RSS.** It does not change: page tables are outside RSS, and the floor of one page per stack stays (O4). O1 is the
  option for RSS.
- **Hot splits.** In the worst case, a loop at the boundary that calls a checked function, each call takes 11 ns
  instead of 4.7 ns.
- **Polls.** Loops of functions without checks that run in the slack of a full slot ask `newstack` on every round. The
  guard stays where it is, so that checked functions still go to the segment.
- **Checks.** ck2 (ratchets of test/, std and gc's run tests, GC stress) passes. goopg's instructions and cycles per
  transaction are unchanged.
- **Found on the way.** Moving the guard down for such polls let checked recursion stay in the slot until it overflowed
  (path/filepath, encoding/json and fmt tests with the debug runtime).

## Result of O1

`stack::rt_shrink_stack`, called from `scanstack` for stopped goroutines that are not in a system call, unless
`GODEBUG=gcshrinkstackoff=1`. It makes three changes to O1 as described in section 5:

- **It skips goroutines that ran since the last collection.** The scheduler counts the runs of each goroutine
  (`G::runs`), and a stack shrinks only when the count is the same as at the previous scan. Busy goroutines would touch
  the pages again soon, and each `madvise` interrupts the other threads to flush their TLBs. A parked goroutine
  therefore shrinks at the second collection after it parked.
- **It also frees the segment** of a goroutine that has gone back to its slot (O3).
- **It does not need the low-water mark.** After a shrink, pages below the new guard and slack are only touched again if
  the stack grows, and that raises `stack_size`. A stack that never grows is covered by `free`, which since O3 drops the
  whole slot.

| stackmem, 10 000 goroutines | RSS / goroutine before | after O1 | gc |
|---|---|---|---|
| depth 0 | 4.8 KiB | 4.8 KiB | 2.9 KiB |
| depth 1000 (about 100 KiB once) | 96.8 KiB | 20.8 KiB | 99.7 KiB |
| depth 5000 (into the segment) | 476.8 KiB | 20.8 KiB | 477.1 KiB |

The remaining 20.8 KiB is the part in use, the 16 KiB margin below the stack pointer, and the floor.

**Cost.** In goopg under `pgbench -S` with 100 clients, stacks shrank twice in a run of 8 s. Instructions per transaction
are unchanged. The cycles differ by 0.5 %, while two copies of the same binary differed by 4 % in the same run.

The test `tests/diff/gcoff.go` (collections forced by a memory limit) fails in about one of five runs under load, with
and without O1.

## etcd after O3, O1 and the symbol-table fix

etcd was built from sweet's sources with dyigo at commit `0d21104`. The load was the same as in 2.2, with two runs per binary.
The "before" binary is sweet's earlier build, which also lacks other changes made since then.

| | Peak RSS | Page tables | Resident in the stack mapping |
|---|---|---|---|
| gc | 92–93 MiB | 0.35 MiB | — |
| dyigo before | 165–169 MiB | 9.3 MiB | 19.4 MiB |
| dyigo after | 141–142 MiB | 2.4 MiB | 19.2 MiB |

- **Peak RSS.** Most of the 25 MiB less comes from giving back the pages of the executable that the symbol table reads
  (commit `6c4c42c`).
- **Page tables.** They drop by 7 MiB because of O3.
- **Stacks.** At the peak the goroutines are busy, so O1 does not apply and the stacks stay as large.
