//! defer, panic and recover (design/03-codegen.md). The values of runtime errors
//! and the messages of fatal panics are made by overlay/runtime/panic.go.

use crate::asm::getg;
use crate::proc;
use crate::types::{Eface, Type};
use crate::{nil_dereference, program, Code};
use std::ptr::{addr_of, addr_of_mut, null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

type Closure = *const Code;

/// Lives in the stack frame of a function containing `defer`.
#[repr(C)]
pub struct DeferFrame {
    /// rbx, rbp, r12-r15, rsp, rip
    regs: [usize; 8],
    prev: *mut DeferFrame,
    defers: *mut Defer,
}
#[repr(C)]
pub struct Defer {
    next: *mut Defer,
    thunk: Closure,
    /// The thunk is the deferred function itself.
    direct: bool,
}
/// type _panic in overlay/runtime/panic.go.
#[repr(C)]
pub struct Panic {
    value: Eface,
    recovered: bool,
    goexit: bool,
    repanicked: bool,
    prev: *mut Panic,
}

std::arch::global_asm!(
    ".globl rt_checkpoint", ".type rt_checkpoint,@function",
    "rt_checkpoint:",
    "mov [rdi], rbx", "mov [rdi+8], rbp", "mov [rdi+16], r12", "mov [rdi+24], r13", "mov [rdi+32], r14",
    "mov [rdi+40], r15", "lea rax, [rsp+8]", "mov [rdi+48], rax", "mov rax, [rsp]", "mov [rdi+56], rax",
    "xor eax, eax", "ret",
    "rt_resume:",
    "mov rbx, [rdi]", "mov rbp, [rdi+8]", "mov r12, [rdi+16]", "mov r13, [rdi+24]", "mov r14, [rdi+32]",
    "mov r15, [rdi+40]", "mov rsp, [rdi+48]", "mov eax, 1", "jmp [rdi+56]",
    // Calls a Go closure: the context goes in r10, the register of `nest`.
    "rt_call_closure:",
    "sub rsp, 8", "mov r10, rdi", "call [rdi]", "add rsp, 8", "ret",
);
extern "C" {
    fn rt_resume(f: *mut DeferFrame) -> !;
    fn rt_call_closure(c: Closure);
}

pub unsafe fn call_closure(c: Closure) {
    rt_call_closure(c)
}

#[no_mangle]
pub unsafe extern "C" fn rt_frame_push(f: *mut DeferFrame) {
    let g = getg();
    (*f).prev = (*g).frame;
    (*f).defers = null_mut();
    // Set by rt_checkpoint, if the frame takes one.
    (*f).regs[7] = 0;
    (*g).frame = f;
}

/// `d` is a record in the frame of the function, or a new one on the heap.
#[no_mangle]
pub unsafe extern "C" fn rt_defer_in(d: *mut Defer, f: *mut DeferFrame, thunk: Closure, direct: bool) {
    crate::gc::shade(thunk.cast());
    crate::gc::shade((*f).defers.cast());
    *d = Defer { next: (*f).defers, thunk, direct };
    (*f).defers = d;
}

/// Runs the remaining deferred calls on a normal return or after a recovery.
#[no_mangle]
pub unsafe extern "C" fn rt_defer_return(f: *mut DeferFrame) {
    let g = getg();
    // reflect runs deferred calls between a deferred stub and its target.
    let callee = (*g).callee;
    while !(*f).defers.is_null() {
        let d = (*f).defers;
        (*f).defers = (*d).next;
        (*g).armed = false;
        (*g).callee = null();
        if (*d).thunk.is_null() {
            nil_dereference();
        }
        call_closure((*d).thunk);
    }
    (*g).callee = callee;
    (*g).frame = (*f).prev;
}

/// The end of a function that calls its deferred functions itself (design/o2/01-defers.md): returns what
/// `rt_defer_end` restores.
#[no_mangle]
pub unsafe extern "C" fn rt_defer_begin() -> *const u8 {
    let g = getg();
    (*g).armed = false;
    std::mem::replace(&mut (*g).callee, null())
}
#[no_mangle]
pub unsafe extern "C" fn rt_defer_end(f: *mut DeferFrame, callee: *const u8) {
    rt_defer_return(f);
    (*getg()).callee = callee;
}

// ---- the recover handshake

/// Called by a deferred thunk with the code pointer it is about to call.
#[no_mangle]
pub unsafe extern "C" fn rt_defer_callee(code: *const u8) {
    let g = getg();
    if (*g).armed {
        (*g).armed = false;
        (*g).callee = code;
    }
}
/// Called by a method wrapper that stands between the thunk and the method.
#[no_mangle]
pub unsafe extern "C" fn rt_defer_forward(wrapper: *const u8, target: *const u8) {
    let g = getg();
    if (*g).callee == wrapper {
        (*g).callee = target;
    }
}
/// Called on entry to a function containing `recover`.
#[no_mangle]
pub unsafe extern "C" fn rt_recover_token(this: *const u8) -> *mut Panic {
    let g = getg();
    if (*g).callee != this {
        return null_mut();
    }
    (*g).callee = null();
    (*g).panics
}
#[no_mangle]
pub unsafe extern "C" fn rt_recover(token: *mut Panic) -> Eface {
    let p = (*getg()).panics;
    if token.is_null() || p != token || (*p).recovered || (*p).goexit {
        return Eface { ty: null(), data: null_mut() };
    }
    (*p).recovered = true;
    (*p).value
}

// ---- panicking

#[no_mangle]
pub unsafe extern "C" fn rt_panic(ty: *const Type, data: *mut u8) -> ! {
    unwind(Panic { value: Eface { ty, data }, recovered: false, goexit: false, repanicked: false, prev: null_mut() })
}
#[no_mangle]
pub unsafe extern "C" fn rt_goexit() -> ! {
    unwind(Panic { value: Eface { ty: null(), data: null_mut() }, recovered: false, goexit: true, repanicked: false, prev: null_mut() })
}

/// runningPanicDefers of overlay/runtime.
pub static mut RUNNING_PANIC_DEFERS: *const AtomicU32 = null();
unsafe fn running_defers(n: u32) {
    if !RUNNING_PANIC_DEFERS.is_null() {
        (*RUNNING_PANIC_DEFERS).fetch_add(n, SeqCst);
    }
}

unsafe fn unwind(mut p: Panic) -> ! {
    let g = getg();
    if !p.goexit {
        running_defers(1);
    }
    p.prev = (*g).panics;
    let me = addr_of_mut!(p);
    (*g).panics = me;
    loop {
        let f = (*g).frame;
        if f.is_null() {
            break;
        }
        let d = (*f).defers;
        if d.is_null() {
            (*g).frame = (*f).prev;
            continue;
        }
        (*f).defers = (*d).next;
        // Calls from C that are younger than `f` are over.
        while !(*g).callback.is_null() && ((*g).callback as usize) < f as usize {
            (*(*g).callback).unwind();
        }
        (*g).armed = !(*d).direct;
        (*g).callee = null();
        if (*d).thunk.is_null() {
            nil_dereference();
        }
        if (*d).direct {
            (*g).callee = *(*d).thunk as *const u8;
        }
        call_closure((*d).thunk);
        (*g).armed = false;
        (*g).callee = null();
        if std::ptr::read_volatile(addr_of!((*me).recovered)) {
            // Panics raised by frames younger than `f` end with them.
            let mut q = (*me).prev;
            let mut goexit = false;
            while !q.is_null() && (q as usize) < f as usize {
                goexit |= (*q).goexit;
                running_defers(if (*q).goexit { 0 } else { u32::MAX });
                q = (*q).prev;
            }
            (*g).panics = q;
            (*g).signal = [0; 4];
            if !(*me).goexit {
                running_defers(u32::MAX);
            }
            if goexit {
                rt_goexit();
            }
            if (*f).regs[7] == 0 {
                crate::fatal("recovery into a frame without checkpoint");
            }
            crate::stack::resume(f as usize);
            rt_resume(f);
        }
    }
    if (*me).goexit {
        (*g).panics = null_mut();
        proc::goexit1();
        std::process::abort()
    }
    // The hook changes the count when it has made known that the program is ending.
    (program().hooks.fatal_panic)(me)
}

#[no_mangle]
pub unsafe extern "C" fn rt_current_panic() -> *mut Panic {
    (*getg()).panics
}

#[repr(C)]
pub struct Complex {
    re: f64,
    im: f64,
}
/// Oracle: runtime/complex.go.
#[no_mangle]
pub extern "C" fn rt_complex_div(nr: f64, ni: f64, mr: f64, mi: f64) -> Complex {
    let (mut e, mut f);
    if mr.abs() >= mi.abs() {
        let ratio = mi / mr;
        let denom = mr + ratio * mi;
        (e, f) = ((nr + ni * ratio) / denom, (ni - nr * ratio) / denom);
    } else {
        let ratio = mr / mi;
        let denom = mi + ratio * mr;
        (e, f) = ((nr * ratio + ni) / denom, (ni * ratio - nr) / denom);
    }
    if e.is_nan() && f.is_nan() {
        // Correct final result to infinities and zeros if applicable (C99 Annex G.5.1).
        let (mut a, mut b, mut c, mut d) = (nr, ni, mr, mi);
        let unit = |x: f64| if x.is_infinite() { 1f64.copysign(x) } else { 0f64.copysign(x) };
        if c == 0.0 && d == 0.0 && (!a.is_nan() || !b.is_nan()) {
            e = f64::INFINITY.copysign(c) * a;
            f = f64::INFINITY.copysign(c) * b;
        } else if (a.is_infinite() || b.is_infinite()) && c.is_finite() && d.is_finite() {
            (a, b) = (unit(a), unit(b));
            e = f64::INFINITY * (a * c + b * d);
            f = f64::INFINITY * (b * c - a * d);
        } else if (c.is_infinite() || d.is_infinite()) && a.is_finite() && b.is_finite() {
            (c, d) = (unit(c), unit(d));
            e = 0.0 * (a * c + b * d);
            f = 0.0 * (b * c - a * d);
        }
    }
    Complex { re: e, im: f }
}
