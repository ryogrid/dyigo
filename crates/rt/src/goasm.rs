//! Entries of the runtime for Go assembly of packages outside the standard library, in gc's ABI0 (design/goasm/03): arguments
//! and results on the stack, no register kept for the caller.

use crate::asm::getg;
use crate::runtime2::*;

/// From the stack check that gc's assembler puts at the start of functions, when the stack pointer `sp` (that of the function)
/// is below `g.stackguard0`: either the goroutine is to be preempted, or its stack has to grow. The size of the frame is not known,
/// so the stack doubles once; the function checks again and comes back if that was not enough.
#[no_mangle]
pub unsafe extern "C" fn rt_goasm_morestack(sp: usize) {
    let gp = getg();
    if gp.is_null() || (*gp).stackguard0 == stackPreempt || (*gp).preempt {
        crate::stack::newstack(0, sp, false);
        return;
    }
    let guard = (*gp).stackguard0;
    crate::stack::newstack(sp.saturating_sub(guard) + 1, sp, false);
}

std::arch::global_asm!(
    // runtime·morestack_noctxt and runtime·morestack (with the closure context in rdx).
    ".globl rt_abi0_morestack_noctxt", ".type rt_abi0_morestack_noctxt,@function",
    ".globl rt_abi0_morestack", ".type rt_abi0_morestack,@function",
    "rt_abi0_morestack_noctxt:",
    "rt_abi0_morestack:",
    "push rbp", "mov rbp, rsp", "push rdx",
    "lea rdi, [rbp + 16]",
    "and rsp, -16",
    "call {morestack}",
    "mov rdx, [rbp - 8]", "mov rsp, rbp", "pop rbp", "ret",

    // runtime·memmove(to, from unsafe.Pointer, n uintptr)
    ".globl rt_abi0_memmove", ".type rt_abi0_memmove,@function",
    "rt_abi0_memmove:",
    "mov rdi, [rsp + 8]", "mov rsi, [rsp + 16]", "mov rdx, [rsp + 24]",
    "push rbp", "mov rbp, rsp", "and rsp, -16",
    "call {memmove}",
    "mov rsp, rbp", "pop rbp", "ret",
    morestack = sym rt_goasm_morestack,
    memmove = sym libc::memmove,
);
