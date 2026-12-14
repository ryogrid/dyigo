//! Assembly: the checks of the stack guard.
//! Oracle: asm_amd64.s, preempt_amd64.s.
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

std::arch::global_asm!(
    ".globl __morestack", ".type __morestack,@function",
    "__morestack:",
    // The function has no frame yet. Make one, so that walks over the stack find it and its caller.
    "pop r11", "push rbp", "push r11", "lea r11, [rsp + 8]", "push r11", "mov rbp, rsp",
    "push rax", "push rdi", "push rsi", "push rdx", "push rcx", "push r8", "push r9",
    "mov rsi, rsp", "mov rdi, r10",
    "sub rsp, 128", "and rsp, -16",
    "movups [rsp], xmm0", "movups [rsp+16], xmm1", "movups [rsp+32], xmm2", "movups [rsp+48], xmm3",
    "movups [rsp+64], xmm4", "movups [rsp+80], xmm5", "movups [rsp+96], xmm6", "movups [rsp+112], xmm7",
    "call {newstack}",
    "movups xmm0, [rsp]", "movups xmm1, [rsp+16]", "movups xmm2, [rsp+32]", "movups xmm3, [rsp+48]",
    "movups xmm4, [rsp+64]", "movups xmm5, [rsp+80]", "movups xmm6, [rsp+96]", "movups xmm7, [rsp+112]",
    "lea rsp, [rbp - 56]",
    "pop r9", "pop r8", "pop rcx", "pop rdx", "pop rsi", "pop rdi", "pop rax",
    "pop r11", "pop r11", "pop rbp",
    "inc r11", "jmp r11",

    // In loops, if the guard is stackPreempt. The caller keeps values in all registers.
    ".globl rt_poll", ".type rt_poll,@function",
    "rt_poll:",
    "push rbp", "mov rbp, rsp",
    "push rax", "push rcx", "push rdx", "push rsi", "push rdi", "push r8", "push r9", "push r10", "push r11",
    "xor edi, edi", "mov rsi, rsp",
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
    "lea rsp, [rbp - 72]",
    "pop r11", "pop r10", "pop r9", "pop r8", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rax", "pop rbp", "ret",
    newstack = sym crate::sched::newstack,
);

/// Sets the stack guard of the current thread.
pub unsafe fn set_guard(guard: usize) {
    std::arch::asm!("mov fs:[0x70], {}", in(reg) guard, options(nostack, preserves_flags));
}
