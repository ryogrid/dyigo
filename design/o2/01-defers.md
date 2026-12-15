# O2.1 Defers without checkpoints

Status: reviewed (see "Review" at the end), being built. Part of "O2 Optimisations at the level of Go" in TODO.md. Section 4 of
design/go-appricable-optimization-methods.md (open-coded defers, panic/recover reachability).

## Now

A function with `defer` (design/03-codegen.md, "Panics, defer and recover"):

1. pushes a `DeferFrame` (`rt_frame_push`) and calls `rt_checkpoint`, which is `returns_twice`, like `setjmp`;
2. registers each deferred call with `rt_defer_in`: a `Defer` record `{next, thunk, direct}` on the stack or the heap, linked to the frame;
3. on a normal return branches to `deferreturn`, where `rt_defer_return` pops and calls the thunks through their code pointers and
   unlinks the frame;
4. keeps its result slots `volatile`, since a recovery returns through the checkpoint.

`unwind` (crates/rt/src/panic.rs) walks `g.frame`, calls the remaining thunks, and after a recovery restores the checkpoint of the frame whose
deferred call recovered (`rt_resume`).

Costs: `returns_twice` makes LLVM keep values out of registers across the checkpoint and disables several passes for the whole function
(no inlining of it into others: `returns_twice` callers are not inlined); volatile result slots; deferred calls are indirect calls through
the runtime, so `defer mu.Unlock()` is never inlined. gc instead open-codes up to 8 defers: it calls them directly at each exit and finds
them through function data during a panic.

In goopg, most mutexes are unlocked in defers, many of them in small hot functions (`SessionRegistry.Get`, catalog lookups).

## Idea

A checkpoint is only needed if execution can come back into the frame after a panic: that is, if one of *its own* deferred calls can
recover. Only a function that contains `recover` and is called directly by the panic sequence can recover. Which functions a frame defers
is mostly known statically. So:

**Level A.** A frame none of whose deferred calls can recover takes no checkpoint. Its results are ordinary, and it does not branch to
`deferreturn` from the checkpoint.

**Level B.** In such a frame, if all `defer` statements are outside of loops (each runs at most once, which escape analysis already uses for
`Storage::Stack` records), the normal exit calls the deferred functions *directly*, newest first, instead of through `rt_defer_return`. LLVM
can then inline the thunk and the deferred function.

Panics keep working as now: records are still linked into the frame, so `unwind` finds and runs them. Only the way back into the frame,
which is never taken, is dropped.

## Which deferred calls can recover

For each `Stmt::Defer { closure, direct, .. }` of the function (TIR after inlining, before emission):

- `direct` and `closure` is `Func(f)` or `Closure(f)`: can recover if `f` *may recover* (below).
- A thunk (`Closure(t)` made by the lowering, `call.rs` "thunk"): the body of `t` names its callee with `DeferCallee(c)`. Can recover if the
  thunk body itself contains `Recover` (this is `defer recover()`, which uses the token of the enclosing function), or if `c` is
  `Static(f)`/`Known(f, _)` and `f` may recover, or if `c` is `Value` or `Method` (unknown target).
- A thunk of a builtin (`call.rs`, `defer close(c)` and the like) has no `DeferCallee`: it cannot recover into this frame, even
  `defer recover()`. Its token is that of the enclosing function F, so what it recovers is the panic during which F itself was deferred,
  and that resumes the frame that deferred F, which counts F as "may recover". A panic raised in F carries another value than the token.
- `Method(x, i)`: can recover unless all targets of the call are known (`Program::targets`) and none may recover.
- Anything else, such as func values: can recover.

A function `f` *may recover* if `f.token.is_some()` (it contains `recover`, see `rt_recover_token`), or if it is a wrapper whose target
(`wrapper_of`) may recover (`rt_defer_forward` passes the handshake on), or if it is external, or if it is a closure made by
`reflect.MakeFunc` or a method value of reflection (these forward too: any function of package reflect counts as "may recover"). The
check follows `wrapper_of` chains.

Defers in the body closures of range-over-func loops register into the frame of the outer function through a captured frame variable.
So every `Stmt::Defer` counts for the owner of its `frame` variable, wherever it is. Level B is off for functions with such defers in closures.

## Level A in detail

In `Emit::func`, for `f.frame.is_some()` and `!can_recover(f)`:

- `rt_frame_push(frame)` as now, but it now clears the saved `rip` slot (`regs[7] = 0`), which `rt_checkpoint` sets.
- No call of `rt_checkpoint`, no branch from it. `Stmt::Return` still goes to `deferreturn`, which calls `rt_defer_return` and returns.
- Result slots are not `volatile` (the `f.frame.is_some()` case in the declaration of results), nor are boxed result variables `kept`.
- `unwind`: before `rt_resume(f)`, if `regs[7] == 0`, the program fails with a fatal error "recovery into a frame without checkpoint". This
  cannot happen if the analysis is right, and makes a mistake obvious instead of jumping to address 0.

Lifetimes of variables (`crates/emit/src/lifetime.rs`), now off in functions with a frame, are on again, since nothing comes back into
the frame. The `calls` entry `""` (a frame makes the function count as calling something unknown, for `drop_checks`) stays: the deferred calls are
still calls.

## Level B in detail

Conditions in addition to Level A: every `Defer` of the function has `mem == Storage::Stack` (escape analysis: once per call), its thunk
is `Closure(t)` or `Func(t)` with `t` known statically, and there are at most 8 of them. The order of registration is then the order of
the text: there is no jump back (loops and backward `goto` would have made the record a heap one), and branches only skip some.

At `deferreturn` (normal exit, and in no other way now):

```
saved = rt_defer_begin()                    ; returns g.callee, clears g.armed and g.callee
for each defer site k, last in the text first:
    if frame.defers == record_k:            ; registered, and the newest one left (inline IR)
        frame.defers = record_k.next        ; a store to the frame, which needs no barrier
        call t_k(ptr nest record_k.thunk)    ; direct call of the known thunk with its closure object
rt_defer_end(frame, saved)                   ; runs what is left (nothing), restores g.callee, unlinks the frame
```

`rt_defer_return` is not called. `g.armed` and `g.callee` stay clear across deferred calls that return normally: every path that sets
them resets them (`rt_defer_return`, `unwind`, the handshake functions). The position of the code is the closing brace (`set_pos(f.end)`),
for tracebacks and `runtime.Caller`, as now.

The test `frame.defers == record_k` is right although `unwind` also writes `frame.defers`: `unwind` can only give control back to
this frame through `rt_resume`, which Level A rules out. So at `deferreturn` the list holds exactly the records that were registered and
not yet run, newest first. Each record is an alloca that holds garbage until registered; the test only compares its address.

If a directly called deferred function panics, the frame still has the remaining records linked, and `unwind` runs them, as now.

For `direct` defers of a function without captures (`Func(f)`), the call is `call f(ptr nest null)`.

**The thunk's handshake.** A thunk calls `rt_defer_callee` with its callee, an opaque call that keeps LLVM from reducing
`defer mu.Unlock()` to the unlock. For a callee `Static(f)` or `Known(f, _)` that cannot recover, the call is left out: the callee
does not look at `g.callee`, and an `armed` that stays set only matters to the next thunk, which is only run by `rt_defer_return`,
`unwind` or Level B, all of which reset it first. This applies to all thunks, also in frames that keep their checkpoint.

## What does not change

Tracebacks (the thunk and the deferred function are on the stack as before), `runtime.Goexit` (unwinds without recovery), the escape
analysis (which already decides the records), and functions that can recover.

## Tests

- tests/diff: a new `defers.go` with defers that do not recover (mutex unlocks, closures changing named results, defers in branches,
  early returns before some defers ran, a deferred call that panics, nested panics with recovery in a caller, `Goexit`), and defers that do
  (method values, func values, `defer recover()`, wrappers of methods that recover), compared with gc, also under `DYIGO_GCSTRESS=1`.
- The existing panic tests of `test/` (recover*.go, defer*.go) and `tests/diff/panics.go`.
- An emit-level check: functions of the test that cannot recover contain no `rt_checkpoint`, and Level B frames no indirect call of a thunk.
- From the review: `defer`/`recover` in range-over-func bodies (recovered there and in a caller); `defer recover()` in a function that is
  itself deferred during a panic; `defer reflect.ValueOf(f).Call(nil)` (must not recover); a deferred reflect method value and a
  `MakeFunc` closure that recover, on a first call; promoted-method wrappers and generic methods that recover; a backward `goto` around
  a `defer` (heap record, Level B off) and a `defer` after a loop; a deferred call at normal exit that panics and is recovered by a
  caller, with the caller's results; `Goexit` from a deferred call while records remain; `runtime.Caller` and a traceback from a
  deferred function at normal exit. All also under `DYIGO_GCSTRESS=1`.

## Expected effect

gc's open-coded defers cost a few instructions; ours now cost a `setjmp`, two runtime calls and indirect calls, plus what
`returns_twice` prevents. Measured afterwards with instruction counts of `pgbench -S` and TPC-H on goopg.

## Review

An agent reviewed this design against the code. It found Level A sound and the ordering argument of Level B right, and these
corrections, all taken in above: the frame has no slot for a saved `g.callee` and `rt_defer_return` would save the null left by the pops
(now `rt_defer_begin`/`rt_defer_end`); `rt_frame_push` did not clear `regs[7]`; `unwind` writes `frame.defers` too (the argument
is now the right one); builtin thunks and `defer recover()` need no checkpoint; defers of range-over-func bodies belong to the owner of
the frame variable; the pop can be inline IR, and the handshake call of thunks can go for callees that cannot recover; lifetimes can be
on in Level A frames. Left for later: a whole-program answer for func values in defers.
