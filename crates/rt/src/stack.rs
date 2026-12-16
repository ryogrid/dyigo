//! Stacks of goroutines. Oracle: stack.go. Design: design/04-runtime.md ("Stacks"), analysis/reduce-goroutine-stack (O3).
//!
//! LLVM does not tell where pointers to a stack are, so stacks do not move: what grows is the part that may be used. At its
//! end is the stack guard, which each function compares with the stack pointer.
//!
//! Each goroutine has a *slot* of `SLOT` bytes, four of which share a window of 2 MiB and so one page of page tables. A
//! function whose frame would not fit into the slot any more runs on an overflow *segment* of the goroutine instead:
//! `__morestack` (asm.rs) copies its arguments on the stack there and calls its body, which returns to `rt_unsplit`, which
//! goes back. The segment stays with the goroutine until it ends. All segments are below all slots, so that frames that
//! were made later are always at lower addresses, as on one stack (panic.rs and symtab.rs compare addresses).

use crate::asm::{getg, rt_mcall_fn, set_guard};
use crate::proc;
use crate::runtime2::*;
use std::ptr::null_mut;
use std::sync::atomic::Ordering::*;
use std::sync::Mutex;

/// Slots: four in each window of 2 MiB.
const SLOT: usize = 512 << 10;
/// Below the stack guard in a slot: for functions of this library and of libc, which do not look at it.
const SLOT_SLACK: usize = 256 << 10;
/// What assembly of Go, which cannot switch to the segment, may use of a slot.
const NOSPLIT_LIMIT: usize = SLOT - (64 << 10);
/// Segments: the first are large, later ones smaller, so that there can be many.
const LARGE: usize = 256 << 20;
const NLARGE: usize = 64 << 10;
const SMALL: usize = 16 << 20;
/// Below the stack guard in a segment.
const SLACK: usize = 512 << 10;
/// What a new goroutine may use, and what it may use on its segment at first.
const INITIAL: usize = 64 << 10;
/// Room at the top of a segment above the arguments that `__morestack` copies.
const TOP: usize = 64;
const WINDOW: usize = 2 << 20;

static mut BASE: usize = 0;
static mut SIZE: usize = 0;
/// Where the slots begin; the segments are below.
static mut SLOTS: usize = 0;
/// Maximum number of goroutines.
static mut MAX: usize = 0;
static mut NSEG: usize = 0;
/// Segments of goroutines that have ended, and the number of segments ever used.
static SEGMENTS: Mutex<(Vec<usize>, usize)> = Mutex::new((Vec::new(), 0));

pub unsafe fn init() {
    let mut size: usize = 64 << 40;
    loop {
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
        let p = libc::mmap(null_mut(), size + WINDOW, libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0);
        if p != libc::MAP_FAILED {
            libc::madvise(p, size + WINDOW, libc::MADV_DONTDUMP);
            // A huge page for each stack would be too much.
            libc::madvise(p, size + WINDOW, libc::MADV_NOHUGEPAGE);
            // Slots share windows only if these are aligned.
            BASE = (p as usize).next_multiple_of(WINDOW);
            SIZE = size;
            // An eighth for slots, at most 4 Mi of them.
            let slots = (size / 8).min(SLOT << 22);
            SLOTS = BASE + size - slots;
            MAX = slots / SLOT;
            let segs = size - slots;
            NSEG = if segs <= LARGE * NLARGE { segs / LARGE } else { NLARGE + (segs - LARGE * NLARGE) / SMALL };
            return;
        }
        size /= 2;
        if size < 8 * LARGE {
            crate::fatal("runtime: cannot reserve address space for stacks");
        }
    }
}
pub unsafe fn max() -> usize {
    MAX
}
/// Is the address in the stack of any goroutine, or in the one in use?
pub unsafe fn contains(p: usize) -> bool {
    let g = getg();
    p.wrapping_sub(BASE) < SIZE || !g.is_null() && ((*g).stack.lo..(*g).stack.hi).contains(&p)
}

/// The slot of the goroutine with index `i` in the list of all goroutines, which keeps it for ever.
pub unsafe fn alloc(gp: *mut G, i: usize) {
    let lo = SLOTS + i * SLOT;
    (*gp).stack = Stack { lo, hi: lo + SLOT };
    (*gp).stack_size = INITIAL;
    (*gp).stackguard0 = guard(gp);
}
/// Gives memory back after the goroutine has ended, unless the stack has remained small.
pub unsafe fn shrink(gp: *mut G) {
    if (*gp).stack_size > INITIAL {
        let (lo, end) = ((*gp).stack.hi - (*gp).stack_size - SLOT_SLACK, (*gp).stack.hi - INITIAL / 2);
        libc::madvise(lo.max((*gp).stack.lo) as _, end - lo.max((*gp).stack.lo), libc::MADV_DONTNEED);
        (*gp).stack_size = INITIAL;
    }
}
/// Gives back all memory of the slot of a dead goroutine.
pub unsafe fn free(gp: *mut G) {
    shrink(gp);
    let lo = (*gp).stack.lo;
    libc::madvise(lo as _, (*gp).stack.hi - lo, libc::MADV_DONTNEED);
}

/// The stack guard without a request to preempt.
pub unsafe fn guard(gp: *const G) -> usize {
    (*gp).stack.hi - (*gp).stack_size
}
/// Has the current goroutine `gp` call `newstack` soon.
pub unsafe fn request(gp: *mut G) {
    (*gp).stackguard0 = stackPreempt;
    set_guard(stackPreempt);
}

unsafe fn on_segment(gp: *const G) -> bool {
    (*gp).seg.hi != 0 && (*gp).stack.hi == (*gp).seg.hi
}
/// What may be used of the current stack at most.
unsafe fn available(gp: *const G) -> usize {
    (*gp).stack.hi - (*gp).stack.lo - if on_segment(gp) { SLACK } else { SLOT_SLACK }
}
/// For the pacer and `debug.SetMaxStack`: the slot and the segment together.
unsafe fn total(gp: *const G) -> usize {
    (*gp).stack_size + if (*gp).seg_ret != 0 { (*gp).base_size } else { 0 }
}
/// Sets the guard of `gp`, which runs on this thread, after its stack changed, unless it is to be preempted.
unsafe fn update_guard(gp: *mut G) {
    if (*gp).stackguard0 != stackPreempt {
        (*gp).stackguard0 = guard(gp);
        set_guard((*gp).stackguard0);
        if (*gp).preempt && (*mp_of(gp)).locks == 0 {
            request(gp); // it came meanwhile
        }
    }
}
unsafe fn account(gp: *mut G) {
    (*mp_of(gp)).locks += 1;
    proc::add_scannable((*mp_of(gp)).p, gp, total(gp));
    (*mp_of(gp)).locks -= 1;
}

unsafe fn overflow(gp: *mut G, sp: usize, max: usize) -> ! {
    set_guard(0);
    (*gp).stackguard0 = 0;
    (*gp).preempt = false;
    let (lo, hi) = ((*gp).stack.lo, (*gp).stack.hi);
    let text = format!("runtime: goroutine stack exceeds {max}-byte limit\nruntime: sp={sp:#x} stack=[{lo:#x}, {hi:#x}]\n");
    crate::write_stderr(text.as_bytes());
    crate::fatal("stack overflow");
}

/// Called by functions whose frame would end below the stack guard, and by loops (with `frame` 0) if the goroutine is to
/// be preempted. With `split`, the caller is `__morestack`, which can continue on the segment: then the result is the top
/// of the segment, below which the function's arguments go; otherwise 0.
pub unsafe extern "C" fn newstack(frame: usize, sp: usize, split: bool) -> usize {
    let gp = getg();
    if gp.is_null() {
        set_guard(0);
        return 0;
    }
    let mp = (*gp).m;
    if gp == (*mp).g0 {
        // The request was for the goroutine that called systemstack.
        set_guard((*gp).stackguard0);
        if sp - frame < (*gp).stackguard0 {
            // For what prints the message.
            (*gp).stackguard0 = 0;
            set_guard(0);
            crate::fatal("morestack on g0");
        }
        return 0;
    }
    if (*gp).preempt || (*gp).stackguard0 == stackPreempt {
        (*gp).stackguard0 = guard(gp);
        set_guard((*gp).stackguard0);
        // Otherwise G::preempt stays set, and the one who has prevented it looks at that.
        if (*gp).preempt && proc::can_preempt(mp) {
            rt_mcall_fn(if (*gp).preempt_stop { proc::preempt_park } else { proc::gopreempt_m });
        }
    }
    let max = crate::symtab::maxstacksize();
    let mut grown = false;
    while sp - frame <= guard(gp) {
        let mut available = available(gp);
        if (*gp).stack_size >= available {
            if split && !on_segment(gp) {
                return enter_segment(gp, frame, max);
            }
            if !on_segment(gp) && frame == 0 && sp > (*gp).stack.lo + (64 << 10) {
                // A poll in a loop of a function without checks (Emit::drop_checks), which runs in the slack below the
                // guard of a full slot. The guard stays: if it moved, checked functions would stay in the slot, below
                // where they go to the segment. The poll asks again each round, which is slow but rare.
                break;
            }
            if !on_segment(gp) && (*gp).stack_size < NOSPLIT_LIMIT {
                // Assembly of Go, which repeats its check after `newstack`: may use more of the slot.
                available = NOSPLIT_LIMIT;
            } else {
                overflow(gp, sp, max);
            }
        }
        let size = ((*gp).stack_size * 2).min(available);
        if size + total(gp) - (*gp).stack_size > max {
            overflow(gp, sp, max);
        }
        (*gp).stack_size = size;
        grown = true;
    }
    if grown {
        account(gp);
    }
    update_guard(gp);
    0
}

/// The function with a frame of `frame` bytes goes on on the segment of `gp`: returns its top.
unsafe fn enter_segment(gp: *mut G, frame: usize, max: usize) -> usize {
    if (*gp).seg.hi == 0 {
        (*gp).seg = segment();
        (*gp).seg_size = INITIAL;
    }
    (*gp).base = (*gp).stack;
    (*gp).base_size = (*gp).stack_size;
    (*gp).stack = (*gp).seg;
    (*gp).stack_size = (*gp).seg_size.max(INITIAL);
    // `__morestack` sets it, but it must not be 0 meanwhile.
    (*gp).seg_ret = (*gp).base.hi;
    let top = (*gp).seg.hi - TOP;
    // Room for arguments on the stack, which are few.
    let sp = top - 4096;
    let available = available(gp);
    while sp - frame <= guard(gp) {
        if (*gp).stack_size >= available {
            overflow(gp, sp, max);
        }
        (*gp).stack_size = ((*gp).stack_size * 2).min(available);
        if total(gp) > max {
            overflow(gp, sp, max);
        }
    }
    account(gp);
    update_guard(gp);
    top
}

/// The function that `__morestack` has called on the segment has returned: back to the slot. Returns where the frame
/// record is that `__morestack` made there.
#[no_mangle]
pub unsafe extern "C" fn rt_leave_segment() -> usize {
    let gp = getg();
    let ret = (*gp).seg_ret;
    leave(gp);
    update_guard(gp);
    ret
}
unsafe fn leave(gp: *mut G) {
    (*gp).seg_size = (*gp).stack_size;
    (*gp).stack = (*gp).base;
    (*gp).stack_size = (*gp).base_size;
    (*gp).seg_ret = 0;
    account(gp);
}
/// Before a panic resumes in the frame at `at`: back to the slot if it is there.
pub unsafe fn resume(at: usize) {
    let gp = getg();
    if (*gp).seg_ret != 0 && ((*gp).base.lo..(*gp).base.hi).contains(&at) {
        leave(gp);
        update_guard(gp);
    }
}
/// Gives back the memory below the stack pointer `sp` of `gp`, which is stopped, if the part of its stack in use has
/// become much smaller than what it may use, as `shrinkstack` of stack.go (analysis/reduce-goroutine-stack, O1). Nothing
/// moves: the pages are read as zeros when they are used again. Called by the collector while it has `gp` with `_Gscan`.
#[no_mangle]
pub unsafe extern "C" fn rt_shrink_stack(gp: *mut G, sp: usize) {
    // Only goroutines that have not run since the last collection: those that run would soon touch the pages again, and
    // each madvise interrupts the other threads of the process to flush their TLBs (2 % more cycles in goopg).
    if std::mem::replace(&mut (*gp).scan_runs, (*gp).runs) != (*gp).runs {
        return;
    }
    // A segment that the goroutine has left holds nothing.
    let seg = (*gp).seg;
    if seg.hi != 0 && !on_segment(gp) && (*gp).seg_size > 0 {
        let low = (seg.hi - (*gp).seg_size - SLACK).max(seg.lo);
        libc::madvise(low as _, seg.hi - low, libc::MADV_DONTNEED);
        (*gp).seg_size = 0;
    }
    let (lo, hi) = ((*gp).stack.lo, (*gp).stack.hi);
    let used = hi - sp;
    if (*gp).stack_size <= INITIAL || used * 4 >= (*gp).stack_size || !(lo..hi).contains(&sp) {
        return;
    }
    let slack = if on_segment(gp) { SLACK } else { SLOT_SLACK };
    let low = (hi - (*gp).stack_size - slack).max(lo);
    // rt_clear_below writes 16 KB below the stack pointer.
    let high = (sp - (16 << 10)) & !4095;
    if high < low + (64 << 10) {
        return;
    }
    libc::madvise(low as _, high - low, libc::MADV_DONTNEED);
    (*gp).stack_size = (used * 2).next_power_of_two().max(INITIAL);
    if (*gp).stackguard0 != stackPreempt {
        // The thread's copy is set from it when the goroutine goes on.
        (*gp).stackguard0 = guard(gp);
    }
    let pp = (*(*getg()).m).p;
    if !pp.is_null() {
        proc::add_scannable(pp, gp, total(gp));
    }
}

/// The part of the slot that is in use while `gp` runs on its segment, or (0, 0).
#[no_mangle]
pub unsafe extern "C" fn rt_stack_base(gp: *const G) -> crate::types::Pair {
    if (*gp).seg_ret != 0 { crate::types::Pair((*gp).seg_ret, (*gp).base.hi) } else { crate::types::Pair(0, 0) }
}
/// The upper end of the stack of `gp`, including its slot if it runs on its segment.
pub unsafe fn top(gp: *const G) -> usize {
    if (*gp).seg_ret != 0 { (*gp).base.hi } else { (*gp).stack.hi }
}

/// A segment, of one that has ended or a new one.
unsafe fn segment() -> Stack {
    let mut s = SEGMENTS.lock().unwrap();
    let i = match s.0.pop() {
        Some(i) => i,
        None => {
            if s.1 == NSEG {
                drop(s);
                crate::fatal("runtime: too many goroutines with deep stacks");
            }
            s.1 += 1;
            s.1 - 1
        }
    };
    let lo = if i < NLARGE { BASE + i * LARGE } else { BASE + NLARGE * LARGE + (i - NLARGE) * SMALL };
    let size = if i < NLARGE { LARGE } else { SMALL };
    Stack { lo, hi: lo + size }
}
/// The goroutine has ended: gives its segment back, and its slot is its stack again.
pub unsafe fn release(gp: *mut G) {
    if (*gp).seg.hi == 0 {
        return;
    }
    if on_segment(gp) {
        (*gp).seg_size = (*gp).stack_size;
        (*gp).stack = (*gp).base;
        (*gp).stack_size = (*gp).base_size;
    }
    let seg = (*gp).seg;
    let lo = (seg.hi - (*gp).seg_size - SLACK).max(seg.lo);
    libc::madvise(lo as _, seg.hi - lo, libc::MADV_DONTNEED);
    let i = if seg.lo < BASE + NLARGE * LARGE { (seg.lo - BASE) / LARGE } else { NLARGE + (seg.lo - BASE - NLARGE * LARGE) / SMALL };
    SEGMENTS.lock().unwrap().0.push(i);
    (*gp).seg = Stack { lo: 0, hi: 0 };
    (*gp).seg_size = 0;
    (*gp).seg_ret = 0;
}

unsafe fn mp_of(gp: *const G) -> *mut M {
    (*gp).m
}

/// Asks the goroutine that runs on `mp` to give up its processor. Both the goroutine and the thread
/// have a stack guard; what is lost in a race is asked for again.
pub unsafe fn request_remote(mp: *mut M, gp: *mut G) {
    (*gp).preempt = true;
    (*gp).stackguard0 = stackPreempt;
    if !(*mp).guard_lock.swap(true, Acquire) {
        if !(*mp).guard.is_null() {
            (*(*mp).guard).store(stackPreempt, SeqCst);
        }
        (*mp).guard_lock.store(false, Release);
    }
}
