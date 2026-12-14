//! Copies of small structs out of the frame, word by word.
//!
//! LLVM copies them with vector registers. Values in the frame are mostly results that a function has
//! just stored field by field, and processors cannot forward several stores to one wider load: it has to
//! wait until all of them are in the cache, which takes longer than the whole copy.

use super::Ref;
use std::ffi::{c_char, c_int, c_uint};

extern "C" {
    fn LLVMGetFirstFunction(m: Ref) -> Ref;
    fn LLVMGetNextFunction(f: Ref) -> Ref;
    fn LLVMGetFirstBasicBlock(f: Ref) -> Ref;
    fn LLVMGetNextBasicBlock(b: Ref) -> Ref;
    fn LLVMGetFirstInstruction(b: Ref) -> Ref;
    fn LLVMGetNextInstruction(i: Ref) -> Ref;
    fn LLVMIsAMemCpyInst(v: Ref) -> Ref;
    fn LLVMIsAMemMoveInst(v: Ref) -> Ref;
    fn LLVMIsAAllocaInst(v: Ref) -> Ref;
    fn LLVMIsAGetElementPtrInst(v: Ref) -> Ref;
    fn LLVMIsAConstantInt(v: Ref) -> Ref;
    fn LLVMGetOperand(v: Ref, i: c_uint) -> Ref;
    fn LLVMGetNumOperands(v: Ref) -> c_int;
    fn LLVMGetGEPSourceElementType(v: Ref) -> Ref;
    fn LLVMConstIntGetZExtValue(v: Ref) -> u64;
    fn LLVMInstructionEraseFromParent(i: Ref);
    fn LLVMCreateBuilderInContext(c: Ref) -> Ref;
    fn LLVMDisposeBuilder(b: Ref);
    fn LLVMPositionBuilderBefore(b: Ref, i: Ref);
    fn LLVMIntTypeInContext(c: Ref, bits: c_uint) -> Ref;
    fn LLVMConstInt(t: Ref, n: u64, sign: c_int) -> Ref;
    fn LLVMBuildGEP2(b: Ref, t: Ref, p: Ref, i: *mut Ref, n: c_uint, name: *const c_char) -> Ref;
    fn LLVMBuildLoad2(b: Ref, t: Ref, p: Ref, name: *const c_char) -> Ref;
    fn LLVMBuildStore(b: Ref, v: Ref, p: Ref) -> Ref;
    fn LLVMSetVolatile(i: Ref, v: c_int);
    fn LLVMSetAlignment(i: Ref, n: c_uint);
}

/// Larger ones are not worth so many instructions.
const MAX: u64 = 64;

/// The offset of an address in a variable of the frame.
unsafe fn frame_offset(p: Ref, byte: Ref) -> Option<u64> {
    if !LLVMIsAAllocaInst(p).is_null() {
        return Some(0);
    }
    if LLVMIsAGetElementPtrInst(p).is_null() || LLVMGetNumOperands(p) != 2 || LLVMGetGEPSourceElementType(p) != byte {
        return None;
    }
    let i = LLVMGetOperand(p, 1);
    if LLVMIsAConstantInt(i).is_null() {
        return None;
    }
    Some(frame_offset(LLVMGetOperand(p, 0), byte)? + LLVMConstIntGetZExtValue(i))
}

/// Replaces the copies in a module, after the optimiser, which knows more about whole ones.
pub unsafe fn split(ctx: Ref, module: Ref) {
    let b = LLVMCreateBuilderInContext(ctx);
    let [byte, long] = [8, 64].map(|n| LLVMIntTypeInContext(ctx, n));
    let mut f = LLVMGetFirstFunction(module);
    while !f.is_null() {
        let mut block = LLVMGetFirstBasicBlock(f);
        while !block.is_null() {
            let mut i = LLVMGetFirstInstruction(block);
            while !i.is_null() {
                let copy = i;
                i = LLVMGetNextInstruction(i);
                let overlap = !LLVMIsAMemMoveInst(copy).is_null();
                if !overlap && LLVMIsAMemCpyInst(copy).is_null() {
                    continue;
                }
                let [to, from, size, volatile] = [0, 1, 2, 3].map(|n| LLVMGetOperand(copy, n));
                if LLVMIsAConstantInt(size).is_null() || LLVMConstIntGetZExtValue(volatile) != 0 {
                    continue;
                }
                let size = LLVMConstIntGetZExtValue(size);
                let Some(start) = frame_offset(from, byte).filter(|_| size > 8 && size <= MAX) else { continue };
                LLVMPositionBuilderBefore(b, copy);
                let place = |p, at| LLVMBuildGEP2(b, byte, p, &mut LLVMConstInt(long, at, 0), 1, c"".as_ptr());
                let store = |(x, at)| {
                    let y = LLVMBuildStore(b, x, place(to, at));
                    LLVMSetVolatile(y, 1);
                    LLVMSetAlignment(y, 1);
                };
                let (mut at, mut values) = (0, vec![]);
                while at < size {
                    // Up to the next word of the variable.
                    let n = (8 - (start + at) % 8).min(size - at);
                    let n = 1 << n.ilog2();
                    let x = LLVMBuildLoad2(b, LLVMIntTypeInContext(ctx, 8 * n as c_uint), place(from, at), c"".as_ptr());
                    // Code generation would put them together again.
                    LLVMSetVolatile(x, 1);
                    LLVMSetAlignment(x, 1);
                    if overlap { values.push((x, at)) } else { store((x, at)) }
                    at += n;
                }
                values.into_iter().for_each(store);
                LLVMInstructionEraseFromParent(copy);
            }
            block = LLVMGetNextBasicBlock(block);
        }
        f = LLVMGetNextFunction(f);
    }
    LLVMDisposeBuilder(b);
}
