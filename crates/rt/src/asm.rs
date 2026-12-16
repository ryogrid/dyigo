//! Assembly: the current goroutine, switches between stacks, the checks of the stack guard.
//! Oracle: asm_amd64.s, preempt_amd64.s.
//!
//! A goroutine can leave any function that calls others on another thread than the one it entered it
//! on. LLVM does not know that, and keeps addresses of thread-local variables in registers. So the
//! two that exist, `rt_tls_g` and the stack guard, are only accessed by single instructions with the
//! segment register, and nothing that uses others (errno, `thread_local!`) may be in a frame that
//! switches. crates/driver/tests/tls.rs looks for violations in an executable.
//!
//! The word at fs:0x70, which the ABI reserves for stacks that are split, has the stack guard of the
//! goroutine that runs on the thread. Generated functions begin with
//!
//! ```text
//!     cmp rsp, fs:[0x70]      or lea r11, [rsp - size of the frame]; cmp r11, fs:[0x70]
//!     jbe slow
//! body:
//!     ...
//! slow:
//!     mov rax, r10            if the function has a closure context
//!     mov r10d, size of the frame
//!     mov r11d, size of the arguments on the stack
//!     call __morestack
//!     ret
//!     mov r10, rax            if the function has a closure context
//!     jmp body
//! ```
//!
//! made by LLVM, which expects `__morestack` to run the code after `ret` on another stack. This one
//! goes on there on the same stack.

use crate::runtime2::{G, M, SAVED_FP};
use crate::types::Pair;
use crate::Code;
use std::mem::offset_of;

/// The current goroutine: g0 if the thread runs the scheduler or C code, null in threads that the
/// runtime does not know.
#[inline(always)]
pub fn getg() -> *mut G {
    let g;
    unsafe { std::arch::asm!("mov {}, fs:[rt_tls_g@TPOFF]", out(reg) g, options(nostack, preserves_flags)) };
    g
}
/// Makes `g` the current goroutine without changing the stack.
pub unsafe fn setg(g: *mut G) {
    std::arch::asm!("mov fs:[rt_tls_g@TPOFF], {}", in(reg) g, options(nostack, preserves_flags));
    set_guard(if g.is_null() { 0 } else { (*g).stackguard0 });
}
/// Sets the stack guard of the current thread.
pub unsafe fn set_guard(guard: usize) {
    std::arch::asm!("mov fs:[0x70], {}", in(reg) guard, options(nostack, preserves_flags));
}
/// The address of the stack guard of the current thread, for others.
pub unsafe fn guard_address() -> *mut std::sync::atomic::AtomicUsize {
    let tcb: usize;
    std::arch::asm!("mov {}, fs:[0]", out(reg) tcb, options(nostack, preserves_flags));
    (tcb + 0x70) as _
}

extern "C" {
    /// Continues `g`. Oracle: gogo.
    pub fn rt_gogo(g: *mut G) -> !;
    /// Leaves the current goroutine, which continues after the call when somebody calls `rt_gogo`,
    /// and runs the func value `f` with it on the stack of g0. Oracle: mcall.
    pub fn rt_mcall(f: *const Code);
    /// The same for a function of this library.
    pub fn rt_mcall_fn(f: unsafe extern "C" fn(*mut G) -> !);
    /// Calls the func value `f`, with `arg` as its argument, on the stack of g0. Oracle: systemstack.
    pub fn rt_systemstack_arg(f: *const Code, arg: *mut u8);
    /// Calls a C function on the stack of g0.
    pub fn rt_asmcgocall(f: crate::cgo::CFunc, arg: *mut libc::c_void) -> i32;
    /// Runs `mstart1` on the current stack, which becomes that of g0, until `rt_mexit`.
    pub fn rt_mstart(g0: *mut G, base: *mut usize);
    pub fn rt_mexit(base: usize) -> !;
    /// From g0 to the goroutine that called C, and back.
    pub fn rt_cgocallback(f: crate::cgo::CFunc, frame: *mut libc::c_void, foreign: bool);
    /// Calls a func value with one or two arguments.
    pub fn rt_call2(f: *const Code, a: *mut u8, b: *mut u8) -> Pair;
    /// New goroutines begin here, see `proc::newproc1`.
    pub fn rt_gostart();
}

/// Does generated code use registers of more than 16 bytes?
pub static WIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Runs `f` on the stack of g0.
pub unsafe fn systemstack<F: FnOnce()>(f: F) {
    // A closure object as Go code makes them: the code, then the captured variables.
    unsafe extern "C" fn call<F: FnOnce()>(f: *mut Option<F>) {
        (*f).take().unwrap()()
    }
    let mut f = Some(f);
    let code: Code = call::<F> as *const u8;
    rt_systemstack_arg(&code, (&raw mut f).cast());
}

std::arch::global_asm!(
    ".pushsection .tbss,\"awT\",@nobits", ".globl rt_tls_g", ".hidden rt_tls_g", ".type rt_tls_g,@object", ".size rt_tls_g, 8",
    ".p2align 3", "rt_tls_g:", ".zero 8", ".popsection",

    // Makes \\g current; r8 is clobbered.
    ".macro SETG g", "mov fs:[rt_tls_g@TPOFF], \\g", "mov r8, [\\g + {guard}]", "mov fs:[0x70], r8", ".endm",
    // struct Saved
    ".macro SAVE", "push rbp", "push rbx", "push r12", "push r13", "push r14", "push r15", ".endm",
    ".macro RESTORE", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp", ".endm",

    ".globl rt_gogo", ".type rt_gogo,@function",
    "rt_gogo:",
    "SETG rdi", "mov rsp, [rdi + {sp}]", "RESTORE",
    // Pointers that another goroutine has left in these registers would be taken for those of this one
    // if it is preempted, see rt_poll.
    "pxor xmm0, xmm0", "pxor xmm1, xmm1", "pxor xmm2, xmm2", "pxor xmm3, xmm3", "pxor xmm4, xmm4", "pxor xmm5, xmm5", "pxor xmm6, xmm6", "pxor xmm7, xmm7",
    "pxor xmm8, xmm8", "pxor xmm9, xmm9", "pxor xmm10, xmm10", "pxor xmm11, xmm11", "pxor xmm12, xmm12", "pxor xmm13, xmm13", "pxor xmm14, xmm14", "pxor xmm15, xmm15",
    "xor eax, eax", "xor ecx, ecx", "xor edx, edx", "xor esi, esi", "xor r9d, r9d", "xor r10d, r10d", "xor r11d, r11d", "ret",

    ".globl rt_mcall_fn", ".type rt_mcall_fn,@function",
    "rt_mcall_fn:",
    "SAVE", "mov r11, rdi", "jmp 2f",
    ".globl rt_mcall", ".type rt_mcall,@function",
    "rt_mcall:",
    "SAVE", "mov r10, rdi", "mov r11, [rdi]",
    "2:", "mov rdi, fs:[rt_tls_g@TPOFF]", "mov [rdi + {sp}], rsp",
    "mov rax, [rdi + {m}]", "mov rcx, [rax + {g0}]", "SETG rcx", "mov rsp, [rcx + {sp}]",
    "xor ebp, ebp", "call r11", "ud2",

    ".globl rt_systemstack", ".type rt_systemstack,@function", ".globl rt_systemstack_arg", ".type rt_systemstack_arg,@function",
    "rt_systemstack:", "rt_systemstack_arg:",
    "SAVE", "lea rbp, [rsp + {fp}]",
    "mov rax, fs:[rt_tls_g@TPOFF]", "mov rdx, [rax + {m}]", "mov rcx, [rdx + {g0}]",
    "mov r10, rdi", "mov rdi, rsi",
    "cmp rax, rcx", "je 3f",
    "mov [rax + {sp}], rsp", "SETG rcx", "mov rsp, [rcx + {sp}]",
    "call [r10]",
    "mov rcx, fs:[rt_tls_g@TPOFF]", "mov rdx, [rcx + {m}]", "mov rax, [rdx + {curg}]", "SETG rax", "mov rsp, [rax + {sp}]",
    "RESTORE", "ret",
    "3:", "sub rsp, 8", "call [r10]", "add rsp, 8", "RESTORE", "ret",

    ".globl rt_asmcgocall", ".type rt_asmcgocall,@function",
    "rt_asmcgocall:",
    "SAVE", "lea rbp, [rsp + {fp}]",
    "mov rbx, fs:[rt_tls_g@TPOFF]", "mov rdx, [rbx + {m}]", "mov rcx, [rdx + {g0}]",
    "mov rax, rdi", "mov rdi, rsi", "mov r12, rsp",
    "cmp rbx, rcx", "je 4f",
    "mov [rbx + {sp}], rsp", "SETG rcx", "mov rsp, [rcx + {sp}]",
    "4:", "and rsp, -16", "call rax",
    "SETG rbx", "mov rsp, r12", "RESTORE", "ret",

    ".globl rt_mstart", ".type rt_mstart,@function",
    "rt_mstart:",
    "SAVE", "sub rsp, 8", "mov [rsi], rsp", "mov [rdi + {sp}], rsp", "xor ebp, ebp", "call {mstart1}", "ud2",
    ".globl rt_mexit", ".type rt_mexit,@function",
    "rt_mexit:", "mov rsp, rdi", "add rsp, 8", "RESTORE", "ret",

    // On the stack of g0, below frames of C. These stay while the goroutine runs, so the scheduler
    // must use the stack below them.
    ".globl rt_cgocallback", ".type rt_cgocallback,@function",
    "rt_cgocallback:",
    "SAVE",
    "mov rax, fs:[rt_tls_g@TPOFF]", "push [rax + {sp}]", "mov [rax + {sp}], rsp",
    "mov rcx, [rax + {m}]", "mov rcx, [rcx + {curg}]", "SETG rcx",
    // The goroutine goes on below `Saved` of rt_asmcgocall, whose frame record is the next one.
    "mov rax, [rcx + {sp}]", "lea rbp, [rax + {fp}]", "lea rsp, [rax - 8]", "and rsp, -16", "push rax", "sub rsp, 8",
    "call {callbackg}",
    "add rsp, 8", "pop rax",
    "mov rcx, fs:[rt_tls_g@TPOFF]", "mov [rcx + {sp}], rax",
    "mov rcx, [rcx + {m}]", "mov rcx, [rcx + {g0}]", "SETG rcx", "mov rsp, [rcx + {sp}]", "pop [rcx + {sp}]",
    "RESTORE", "ret",

    ".globl rt_call2", ".type rt_call2,@function",
    "rt_call2:", "mov r10, rdi", "mov rdi, rsi", "mov rsi, rdx", "jmp [r10]",

    // newproc1 has put the func value in r12 and runtime.rtGoexit, which calls it, in r13.
    ".globl rt_gostart", ".type rt_gostart,@function",
    "rt_gostart:", "nop", "mov rdi, r12", "call r13", "call {goexit1}", "ud2",

    // A system call begins: publishes the registers and the stack of the caller, whose frame stays.
    ".globl rt_entersyscall", ".type rt_entersyscall,@function",
    "rt_entersyscall:",
    "mov rdi, [rsp]", "lea rsi, [rsp + 8]", "mov rdx, rbp",
    "mov rax, fs:[rt_tls_g@TPOFF]", "mov [rax + {regs}], rbx", "mov [rax + {regs} + 8], r12", "mov [rax + {regs} + 16], r13",
    "mov [rax + {regs} + 24], r14", "mov [rax + {regs} + 32], r15", "jmp {reentersyscall}",
    ".globl rt_entersyscallblock", ".type rt_entersyscallblock,@function",
    "rt_entersyscallblock:",
    "mov rdi, [rsp]", "lea rsi, [rsp + 8]", "mov rdx, rbp",
    "mov rax, fs:[rt_tls_g@TPOFF]", "mov [rax + {regs}], rbx", "mov [rax + {regs} + 8], r12", "mov [rax + {regs} + 16], r13",
    "mov [rax + {regs} + 24], r14", "mov [rax + {regs} + 32], r15", "jmp {entersyscallblock}",

    ".globl rt_cgocall", ".type rt_cgocall,@function",
    "rt_cgocall:",
    "SAVE", "lea rbp, [rsp + {fp}]",
    "mov rax, fs:[rt_tls_g@TPOFF]", "mov [rax + {regs}], rbx", "mov [rax + {regs} + 8], r12", "mov [rax + {regs} + 16], r13",
    "mov [rax + {regs} + 24], r14", "mov [rax + {regs} + 32], r15",
    "mov rdx, rsp", "sub rsp, 8", "call {cgocall}", "add rsp, 8", "RESTORE", "ret",
    guard = const offset_of!(G, stackguard0), sp = const offset_of!(G, sched), m = const offset_of!(G, m),
    g0 = const offset_of!(M, g0), curg = const offset_of!(M, curg), fp = const SAVED_FP, regs = const offset_of!(G, syscallregs),
    mstart1 = sym crate::proc::mstart1, goexit1 = sym crate::proc::goexit1, callbackg = sym crate::cgo::callbackg,
    reentersyscall = sym crate::proc::reentersyscall, entersyscallblock = sym crate::proc::entersyscallblock,
    cgocall = sym crate::cgo::cgocall,
);

std::arch::global_asm!(
    ".globl __morestack", ".type __morestack,@function",
    "__morestack:",
    // The size of the arguments on the stack is wanted later, and goes into the upper half of r10.
    "shl r11, 32", "or r10, r11",
    // The function has no frame yet. Make one, so that walks over the stack find it and its caller.
    "pop r11", "push rbp", "push r11", "lea r11, [rsp + 8]", "push r11", "mov rbp, rsp",
    "push rax", "push rdi", "push rsi", "push rdx", "push rcx", "push r8", "push r9", "push r10",
    "mov rsi, rsp", "mov edi, r10d", "mov edx, 1",
    "sub rsp, 128", "and rsp, -16",
    "movups [rsp], xmm0", "movups [rsp+16], xmm1", "movups [rsp+32], xmm2", "movups [rsp+48], xmm3",
    "movups [rsp+64], xmm4", "movups [rsp+80], xmm5", "movups [rsp+96], xmm6", "movups [rsp+112], xmm7",
    "call {newstack}",
    "movups xmm0, [rsp]", "movups xmm1, [rsp+16]", "movups xmm2, [rsp+32]", "movups xmm3, [rsp+48]",
    "movups xmm4, [rsp+64]", "movups xmm5, [rsp+80]", "movups xmm6, [rsp+96]", "movups xmm7, [rsp+112]",
    "test rax, rax", "jnz 5f",
    "lea rsp, [rbp - 64]",
    "pop r10", "pop r9", "pop r8", "pop rcx", "pop rdx", "pop rsi", "pop rdi", "pop rax",
    "pop r11", "pop r11", "pop rbp",
    "inc r11", "jmp r11",
    // The body runs on the segment, whose top is in rax (stack.rs), with a copy of the arguments on the stack and a
    // return address that leads to rt_unsplit. Its frame record links to the one made above, at rbp + 16.
    "5:",
    "mov r11, [rbp - 64]", "shr r11, 32",
    "lea rcx, [r11 + 15]", "and rcx, -16", "sub rax, rcx",
    "mov rdi, rax", "lea rsi, [rbp + 32]", "mov rcx, r11", "rep movsb",
    "lea r10, [rax - 8]", "lea r11, [rip + rt_unsplit]", "mov [r10], r11",
    "mov rcx, fs:[rt_tls_g@TPOFF]", "lea rdx, [rbp + 16]", "mov [rcx + {seg_ret}], rdx",
    "mov r11, [rbp + 8]", "inc r11",
    "mov r9, [rbp - 56]", "mov r8, [rbp - 48]", "mov rcx, [rbp - 40]", "mov rdx, [rbp - 32]",
    "mov rsi, [rbp - 24]", "mov rdi, [rbp - 16]", "mov rax, [rbp - 8]",
    "lea rbp, [rbp + 16]", "mov rsp, r10", "jmp r11",

    // The body has returned, with results in rax, rdx, rcx, r8 and xmm0 to xmm3: back to the slot, and to the caller.
    ".globl rt_unsplit", ".type rt_unsplit,@function",
    "rt_unsplit:",
    "push rax", "push rdx", "push rcx", "push r8", "sub rsp, 64",
    "movups [rsp], xmm0", "movups [rsp+16], xmm1", "movups [rsp+32], xmm2", "movups [rsp+48], xmm3",
    "call {leave}",
    "mov r11, rax",
    "movups xmm0, [rsp]", "movups xmm1, [rsp+16]", "movups xmm2, [rsp+32]", "movups xmm3, [rsp+48]",
    "add rsp, 64", "pop r8", "pop rcx", "pop rdx", "pop rax",
    "mov rbp, [r11]", "lea rsp, [r11 + 8]", "ret",

    // In loops, if the guard is stackPreempt. The caller keeps values in all registers.
    ".globl rt_poll", ".type rt_poll,@function",
    "rt_poll:",
    "push rbp", "mov rbp, rsp",
    "push rax", "push rcx", "push rdx", "push rsi", "push rdi", "push r8", "push r9", "push r10", "push r11",
    "xor edi, edi", "mov rsi, rsp", "xor edx, edx",
    "cmp byte ptr [rip + {wide}], 0", "jne 2f",
    "sub rsp, 256", "and rsp, -16",
    "movups [rsp], xmm0", "movups [rsp+16], xmm1", "movups [rsp+32], xmm2", "movups [rsp+48], xmm3",
    "movups [rsp+64], xmm4", "movups [rsp+80], xmm5", "movups [rsp+96], xmm6", "movups [rsp+112], xmm7",
    "movups [rsp+128], xmm8", "movups [rsp+144], xmm9", "movups [rsp+160], xmm10", "movups [rsp+176], xmm11",
    "movups [rsp+192], xmm12", "movups [rsp+208], xmm13", "movups [rsp+224], xmm14", "movups [rsp+240], xmm15",
    "call {newstack}",
    "movups xmm0, [rsp]", "movups xmm1, [rsp+16]", "movups xmm2, [rsp+32]", "movups xmm3, [rsp+48]",
    "movups xmm4, [rsp+64]", "movups xmm5, [rsp+80]", "movups xmm6, [rsp+96]", "movups xmm7, [rsp+112]",
    "movups xmm8, [rsp+128]", "movups xmm9, [rsp+144]", "movups xmm10, [rsp+160]", "movups xmm11, [rsp+176]",
    "movups xmm12, [rsp+192]", "movups xmm13, [rsp+208]", "movups xmm14, [rsp+224]", "movups xmm15, [rsp+240]",
    "3:", "lea rsp, [rbp - 72]",
    "pop r11", "pop r10", "pop r9", "pop r8", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rax", "pop rbp", "ret",
    // All vector and mask registers, in the standard format. The header has to be zero.
    "2:", "sub rsp, 2688", "and rsp, -64",
    "xor eax, eax", "mov [rsp+512], rax", "mov [rsp+520], rax", "mov [rsp+528], rax", "mov [rsp+536], rax", "mov [rsp+544], rax", "mov [rsp+552], rax", "mov [rsp+560], rax", "mov [rsp+568], rax",
    "mov eax, 0xe6", "xor edx, edx", "xsave [rsp]",
    "call {newstack}",
    "mov eax, 0xe6", "xor edx, edx", "xrstor [rsp]", "jmp 3b",
    newstack = sym crate::stack::newstack, wide = sym WIDE, leave = sym crate::stack::rt_leave_segment,
    seg_ret = const std::mem::offset_of!(G, seg_ret),
);
