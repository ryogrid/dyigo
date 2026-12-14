//! Stacks of goroutines. Oracle: stack.go.
//!
//! All stacks are in one reserved range, without guard pages between them. LLVM does not tell where
//! pointers to a stack are, so stacks do not move: what grows is the part that may be used. At its end
//! is the stack guard, which each function compares with the stack pointer. So the runtime knows
//! which stacks have become large, and gives their memory back when the goroutine has ended.

use crate::asm::{getg, rt_mcall_fn, set_guard};
use crate::proc;
use crate::runtime2::*;
use std::ptr::null_mut;
use std::sync::atomic::Ordering::*;

/// The first stacks are large. Later ones are small, so that there can be millions.
const LARGE: usize = 256 << 20;
const NLARGE: usize = 64 << 10;
const SMALL: usize = 16 << 20;
/// Below the stack guard: for functions of this library and of libc, which do not look at it.
const SLACK: usize = 512 << 10;
/// What a new goroutine may use.
const INITIAL: usize = 64 << 10;

static mut BASE: usize = 0;
static mut SIZE: usize = 0;
/// Maximum number of goroutines.
static mut MAX: usize = 0;

pub unsafe fn init() {
    let mut size: usize = 64 << 40;
    loop {
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
        let p = libc::mmap(null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0);
        if p != libc::MAP_FAILED {
            libc::madvise(p, size, libc::MADV_DONTDUMP);
            // A huge page for each stack would be too much.
            libc::madvise(p, size, libc::MADV_NOHUGEPAGE);
            (BASE, SIZE) = (p as usize, size);
            MAX = if size <= LARGE * NLARGE { size / LARGE } else { NLARGE + (size - LARGE * NLARGE) / SMALL };
            return;
        }
        size /= 2;
        if size < LARGE {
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

/// The stack of the goroutine with index `i` in the list of all goroutines, which keeps it for ever.
pub unsafe fn alloc(gp: *mut G, i: usize) {
    let (lo, size) = if i < NLARGE { (BASE + i * LARGE, LARGE) } else { (BASE + NLARGE * LARGE + (i - NLARGE) * SMALL, SMALL) };
    (*gp).stack = Stack { lo, hi: lo + size };
    (*gp).stack_size = INITIAL;
    (*gp).stackguard0 = guard(gp);
}
/// Gives memory back after the goroutine has ended, unless the stack has remained small.
pub unsafe fn shrink(gp: *mut G) {
    if (*gp).stack_size > INITIAL {
        let (lo, end) = ((*gp).stack.hi - (*gp).stack_size - SLACK, (*gp).stack.hi - INITIAL / 2);
        libc::madvise(lo as _, end - lo, libc::MADV_DONTNEED);
        (*gp).stack_size = INITIAL;
    }
}
/// Gives back all memory of the stack of a dead goroutine.
pub unsafe fn free(gp: *mut G) {
    shrink(gp);
    let lo = (*gp).stack.hi - INITIAL - SLACK / 8;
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

/// Called by functions whose frame would end below the stack guard, and by loops (with `frame` 0) if
/// the goroutine is to be preempted.
pub unsafe extern "C" fn newstack(frame: usize, sp: usize) {
    let gp = getg();
    if gp.is_null() {
        return set_guard(0);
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
        return;
    }
    if (*gp).preempt || (*gp).stackguard0 == stackPreempt {
        (*gp).stackguard0 = guard(gp);
        set_guard((*gp).stackguard0);
        // Otherwise G::preempt stays set, and the one who has prevented it looks at that.
        if (*gp).preempt && proc::can_preempt(mp) {
            rt_mcall_fn(if (*gp).preempt_stop { proc::preempt_park } else { proc::gopreempt_m });
        }
    }
    while sp - frame <= guard(gp) {
        let max = crate::symtab::maxstacksize();
        let available = (*gp).stack.hi - (*gp).stack.lo - SLACK;
        let size = (*gp).stack_size * 2;
        if size > max || (*gp).stack_size >= available {
            set_guard(0);
            (*gp).stackguard0 = 0;
            (*gp).preempt = false;
            let (lo, hi) = ((*gp).stack.lo, (*gp).stack.hi);
            let text = format!("runtime: goroutine stack exceeds {max}-byte limit\nruntime: sp={sp:#x} stack=[{lo:#x}, {hi:#x}]\n");
            crate::write_stderr(text.as_bytes());
            crate::fatal("stack overflow");
        }
        (*gp).stack_size = size.min(available);
        (*mp_of(gp)).locks += 1;
        proc::add_scannable((*mp_of(gp)).p, gp, (*gp).stack_size);
        (*mp_of(gp)).locks -= 1;
    }
    if (*gp).stackguard0 != stackPreempt {
        (*gp).stackguard0 = guard(gp);
        set_guard((*gp).stackguard0);
        if (*gp).preempt && (*mp_of(gp)).locks == 0 {
            request(gp); // it came meanwhile
        }
    }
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
