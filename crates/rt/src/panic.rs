//! defer, panic, recover and runtime errors (design/03-codegen.md).

use crate::sched::{self, getg};
use crate::types::*;
use crate::{bytes, gc, strings, write_stderr, PROGRAM};
use std::ptr::{addr_of, addr_of_mut, null, null_mut};

type Closure = *const extern "C" fn();

/// Lives in the stack frame of a function containing `defer`.
#[repr(C)]
pub struct DeferFrame {
    /// rbx, rbp, r12-r15, rsp, rip
    regs: [usize; 8],
    prev: *mut DeferFrame,
    defers: *mut Defer,
}
#[repr(C)]
struct Defer {
    next: *mut Defer,
    thunk: Closure,
    /// The thunk is the deferred function itself.
    direct: bool,
}
pub struct Panic {
    value: Eface,
    recovered: bool,
    goexit: bool,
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
    (*g).frame = f;
}

#[no_mangle]
pub unsafe extern "C" fn rt_defer(f: *mut DeferFrame, thunk: Closure, direct: bool) {
    let d: *mut Defer = gc::alloc_raw(size_of::<Defer>(), false).cast();
    *d = Defer { next: (*f).defers, thunk, direct };
    (*f).defers = d;
}

/// Runs the remaining deferred calls on a normal return or after a recovery.
#[no_mangle]
pub unsafe extern "C" fn rt_defer_return(f: *mut DeferFrame) {
    let g = getg();
    while !(*f).defers.is_null() {
        let d = (*f).defers;
        (*f).defers = (*d).next;
        (*g).armed = false;
        (*g).callee = null();
        if (*d).thunk.is_null() {
            rt_panic_nil();
        }
        call_closure((*d).thunk);
    }
    (*g).frame = (*f).prev;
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
pub unsafe extern "C" fn rt_panic(ty: *const RType, data: *mut u8) -> ! {
    if ty.is_null() {
        // Since Go 1.21 panic(nil) raises a *runtime.PanicNilError.
        throw_value("panic called with nil argument (use GODEBUG=panicnil=1 to disable)".into());
    }
    unwind(Panic { value: Eface { ty, data }, recovered: false, goexit: false, prev: null_mut() })
}
#[no_mangle]
pub unsafe extern "C" fn rt_goexit() -> ! {
    unwind(Panic { value: Eface { ty: null(), data: null_mut() }, recovered: false, goexit: true, prev: null_mut() })
}

unsafe fn unwind(mut p: Panic) -> ! {
    let g = getg();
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
        (*g).armed = !(*d).direct;
        (*g).callee = null();
        if (*d).thunk.is_null() {
            rt_panic_nil();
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
                q = (*q).prev;
            }
            (*g).panics = q;
            if goexit {
                rt_goexit();
            }
            rt_resume(f);
        }
    }
    if (*me).goexit {
        (*g).panics = null_mut();
        sched::finish();
    }
    print_panics(me);
    write_stderr(format!("\ngoroutine {} [running]:\n", (*g).id).as_bytes());
    libc::_exit(2)
}

unsafe fn print_panics(p: *mut Panic) {
    if !(*p).prev.is_null() {
        print_panics((*p).prev);
        if !(*(*p).prev).goexit {
            write_stderr(b"\t");
        }
    }
    if (*p).goexit {
        return;
    }
    let v = (*p).value;
    let mut s = b"panic: ".to_vec();
    s.extend(describe(v));
    if (*p).recovered {
        s.extend(b" [recovered]");
    }
    s.push(b'\n');
    write_stderr(&s);
}

/// Text of a panic value, as printpanicval does.
unsafe fn describe(v: Eface) -> Vec<u8> {
    let t = &*v.ty;
    for m in t.methods() {
        if m.sig == (*PROGRAM).error_sig && matches!(bytes(m.name), b"Error" | b"String") {
            let f: extern "C" fn(*mut u8) -> Str = std::mem::transmute(m.func);
            return bytes(f(v.data)).to_vec();
        }
    }
    let p = data_ptr(v.ty, &v.data);
    let text = match t.kind {
        BOOL => (*p != 0).to_string(),
        INT | INT64 => p.cast::<i64>().read().to_string(),
        INT8 => p.cast::<i8>().read().to_string(),
        INT16 => p.cast::<i16>().read().to_string(),
        INT32 => p.cast::<i32>().read().to_string(),
        UINT | UINT64 | UINTPTR => p.cast::<u64>().read().to_string(),
        UINT8 => p.read().to_string(),
        UINT16 => p.cast::<u16>().read().to_string(),
        UINT32 => p.cast::<u32>().read().to_string(),
        FLOAT32 => crate::print::float32(p.cast::<f32>().read()),
        FLOAT64 => crate::print::float(p.cast::<f64>().read()),
        COMPLEX64 => crate::print::complex(crate::print::float32(p.cast::<f32>().read()), crate::print::float32(p.cast::<f32>().add(1).read())),
        COMPLEX128 => crate::print::complex(crate::print::float(p.cast::<f64>().read()), crate::print::float(p.cast::<f64>().add(1).read())),
        STRING => {
            let s = bytes(p.cast::<Str>().read());
            if t.flags & F_NAMED == 0 {
                return s.to_vec();
            }
            return [t.name().as_bytes(), b"(\"", s, b"\")"].concat();
        }
        _ => return format!("({}) {:?}", t.name(), v.data).into_bytes(),
    };
    if t.flags & F_NAMED != 0 { format!("{}({text})", t.name()).into_bytes() } else { text.into_bytes() }
}

// ---- runtime errors

/// The runtime's error type: a boxed string with an `Error` method.
static mut ERROR_TYPE: RType = RType {
    size: 16, kind: STRING, flags: F_NAMED | F_COMPARABLE, align: 8, nfields: 0,
    name: Str { ptr: b"runtime.Error".as_ptr(), len: 13 }, elem: null(), key: null(), len: 0, fields: null(),
    methods: null(), nmethods: 1,
};
static mut ERROR_METHOD: Method = Method { name: Str { ptr: b"Error".as_ptr(), len: 5 }, sig: null(), func: null() };

extern "C" fn error_method(data: *const Str) -> Str {
    unsafe { *data }
}

extern "C" fn fault_handler(sig: i32, info: *mut libc::siginfo_t, uc: *mut libc::c_void) {
    unsafe {
        let g = getg();
        let addr = (*info).si_addr() as usize;
        if !g.is_null() && addr < (*g).stack_lo + 65536 && addr + (1 << 20) > (*g).stack_lo {
            write_stderr(b"runtime: goroutine stack exceeds 1000000000-byte limit\n");
            crate::fatal("stack overflow");
        }
        let pc = (*uc.cast::<libc::ucontext_t>()).uc_mcontext.gregs[libc::REG_RIP as usize];
        // Generated code checks pointers explicitly, so any other fault is a bug.
        write_stderr(format!("unexpected fault address {addr:#x} at pc={pc:#x}\n").as_bytes());
        crate::fatal(&format!("fault (signal {sig})"));
    }
}

pub unsafe fn init() {
    ERROR_METHOD.sig = (*PROGRAM).error_sig;
    ERROR_METHOD.func = error_method as *const u8;
    ERROR_TYPE.methods = addr_of!(ERROR_METHOD);
    let mut sa: libc::sigaction = std::mem::zeroed();
    sa.sa_sigaction = fault_handler as *const () as usize;
    sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
    for s in [libc::SIGSEGV, libc::SIGBUS] {
        libc::sigaction(s, &sa, null_mut());
    }
}

pub unsafe fn throw_value(msg: String) -> ! {
    let s = strings::new_string(msg.as_bytes());
    let b: *mut Str = gc::alloc_raw(16, false).cast();
    *b = s;
    drop(msg); // unwinding by rt_resume runs no destructors
    rt_panic(addr_of!(ERROR_TYPE), b.cast())
}
pub unsafe fn runtime_error(msg: String) -> ! {
    throw_value(format!("runtime error: {msg}"))
}

#[no_mangle]
pub unsafe extern "C" fn rt_panic_nil() -> ! {
    runtime_error("invalid memory address or nil pointer dereference".into())
}
#[no_mangle]
pub unsafe extern "C" fn rt_panic_divide() -> ! {
    runtime_error("integer divide by zero".into())
}
#[no_mangle]
pub unsafe extern "C" fn rt_panic_shift() -> ! {
    runtime_error("negative shift amount".into())
}
#[no_mangle]
pub unsafe extern "C" fn rt_panic_index(i: i64, n: i64, signed: bool) -> ! {
    if signed && i < 0 {
        runtime_error(format!("index out of range [{i}]"));
    }
    runtime_error(format!("index out of range [{}] with length {n}", i as u64))
}
/// `kind`: 0 = high bound against capacity, 1 = high against length,
/// 2 = low against high, 3 = max against capacity, 4 = high against max,
/// 5 = max against length (arrays), 6 = low against high with a max.
#[no_mangle]
pub unsafe extern "C" fn rt_panic_slice(i: i64, n: i64, kind: i32) -> ! {
    let neg = i < 0;
    runtime_error(match kind {
        0 if neg => format!("slice bounds out of range [:{i}]"),
        0 => format!("slice bounds out of range [:{i}] with capacity {n}"),
        1 if neg => format!("slice bounds out of range [:{i}]"),
        1 => format!("slice bounds out of range [:{i}] with length {n}"),
        2 if neg => format!("slice bounds out of range [{i}:]"),
        2 => format!("slice bounds out of range [{i}:{n}]"),
        3 if neg => format!("slice bounds out of range [::{i}]"),
        3 => format!("slice bounds out of range [::{i}] with capacity {n}"),
        4 if neg => format!("slice bounds out of range [:{i}:]"),
        4 => format!("slice bounds out of range [:{i}:{n}]"),
        5 if neg => format!("slice bounds out of range [::{i}]"),
        5 => format!("slice bounds out of range [::{i}] with length {n}"),
        _ if neg => format!("slice bounds out of range [{i}::]"),
        _ => format!("slice bounds out of range [{i}:{n}:]"),
    })
}
#[no_mangle]
pub unsafe extern "C" fn rt_panic_to_array(have: i64, want: i64) -> ! {
    runtime_error(format!("cannot convert slice with length {have} to array or pointer to array with length {want}"))
}

/// Oracle: runtime.panicrangestate.
#[no_mangle]
pub unsafe extern "C" fn rt_panic_range_state(state: i64) -> ! {
    runtime_error(
        match state {
            0 => "range function continued iteration after function for loop body returned false",
            2 => "range function continued iteration after loop body panic",
            3 => "range function continued iteration after whole loop exit",
            _ => "range function recovered a loop body panic and did not resume panicking",
        }
        .into(),
    )
}

/// Checks unsafe.Slice (element size) and unsafe.String (-1).
#[no_mangle]
pub unsafe extern "C" fn rt_unsafe_slice_check(p: *const u8, n: i64, size: i64) {
    let what = if size < 0 { "unsafe.String" } else { "unsafe.Slice" };
    let bytes = n.checked_mul(size.abs());
    if n < 0 || bytes.is_none_or(|b| b > 1 << 47) {
        runtime_error(format!("{what}: len out of range"));
    }
    if p.is_null() && n > 0 {
        runtime_error(format!("{what}: ptr is nil and len is not zero"));
    }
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
