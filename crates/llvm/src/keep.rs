//! Keeps objects visible to the collector while loops use them.
//!
//! Stacks are scanned conservatively: an object lives as long as some address inside of it is in a register or on
//! the stack. Strength reduction breaks that when code is generated. In
//!
//! ```text
//!     for i := range s { f(s[i]) }
//! ```
//!
//! it can decide to keep only the address behind the array and an index that counts up to zero. That
//! address can belong to the next object. So, after the optimiser, each loop in which the collector can
//! run gets one use of the base of every address that is computed in it, at the poll, which is hardly
//! ever executed, or else behind a call. Being used there, the base stays in a register or on the stack
//! in the whole loop, and in those inside of it. Risk R1 in design/00-overview.md.

use crate::Ref;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::{c_char, c_int, c_uint};
use std::rc::Rc;

extern "C" {
    fn LLVMGetModuleContext(m: Ref) -> Ref;
    fn LLVMGetMDKindIDInContext(c: Ref, name: *const c_char, n: c_uint) -> c_uint;
    fn LLVMGetMetadata(i: Ref, kind: c_uint) -> Ref;
    fn LLVMSetMetadata(i: Ref, kind: c_uint, md: Ref);
    fn LLVMGetFirstFunction(m: Ref) -> Ref;
    fn LLVMGetNextFunction(f: Ref) -> Ref;
    fn LLVMGetFirstBasicBlock(f: Ref) -> Ref;
    fn LLVMGetNextBasicBlock(b: Ref) -> Ref;
    fn LLVMGetFirstInstruction(b: Ref) -> Ref;
    fn LLVMGetNextInstruction(i: Ref) -> Ref;
    fn LLVMGetBasicBlockTerminator(b: Ref) -> Ref;
    fn LLVMGetInstructionParent(i: Ref) -> Ref;
    fn LLVMGetInstructionOpcode(i: Ref) -> c_int;
    fn LLVMGetNumSuccessors(i: Ref) -> c_uint;
    fn LLVMGetSuccessor(i: Ref, n: c_uint) -> Ref;
    fn LLVMGetNumOperands(v: Ref) -> c_int;
    fn LLVMGetOperand(v: Ref, n: c_uint) -> Ref;
    fn LLVMCountIncoming(phi: Ref) -> c_uint;
    fn LLVMGetIncomingValue(phi: Ref, n: c_uint) -> Ref;
    fn LLVMIsAInstruction(v: Ref) -> Ref;
    fn LLVMIsAConstant(v: Ref) -> Ref;
    fn LLVMIsAIntrinsicInst(v: Ref) -> Ref;
    fn LLVMGetCalledValue(i: Ref) -> Ref;
    fn LLVMIsAInlineAsm(v: Ref) -> Ref;
    fn LLVMGetValueName2(v: Ref, len: *mut usize) -> *const c_char;
    fn LLVMTypeOf(v: Ref) -> Ref;
    fn LLVMGetTypeKind(t: Ref) -> c_int;
    fn LLVMVoidTypeInContext(c: Ref) -> Ref;
    fn LLVMFunctionType(ret: Ref, params: *mut Ref, n: c_uint, vararg: c_int) -> Ref;
    fn LLVMGetInlineAsm(
        ty: Ref, asm: *const c_char, n: usize, constraints: *const c_char, m: usize, effects: c_int, align: c_int, dialect: c_int, unwind: c_int,
    ) -> Ref;
    fn LLVMCreateBuilderInContext(c: Ref) -> Ref;
    fn LLVMDisposeBuilder(b: Ref);
    fn LLVMPositionBuilderBefore(b: Ref, i: Ref);
    fn LLVMInstructionEraseFromParent(i: Ref);
    fn LLVMBuildCall2(b: Ref, ty: Ref, f: Ref, args: *mut Ref, n: c_uint, name: *const c_char) -> Ref;
}
// LLVMOpcode
const CALL: c_int = 45;
const PHI: c_int = 44;
const SELECT: c_int = 46;
const GEP: c_int = 29;
const ALLOCA: c_int = 26;
/// LLVMTypeKind. Vectorised loops compute several addresses at once.
const VECTOR: c_int = 13;

/// Removes write barriers for variables in the frame of the function itself, which are known only after the optimiser
/// has followed the pointers to them. They need none, and functions that must not have barriers write to
/// variables in this way (`recordspan` in mheap.go). Oracle: needwb in ssa/writebarrier.go.
pub unsafe fn drop_frame_barriers(m: Ref) {
    let ctx = LLVMGetModuleContext(m);
    let implicit = LLVMGetMDKindIDInContext(ctx, c"make.implicit".as_ptr(), 13);
    let mut f = LLVMGetFirstFunction(m);
    while !f.is_null() {
        let mut dropped = false;
        let mut b = LLVMGetFirstBasicBlock(f);
        while !b.is_null() {
            let mut i = LLVMGetFirstInstruction(b);
            while !i.is_null() {
                let next = LLVMGetNextInstruction(i);
                if LLVMGetInstructionOpcode(i) == CALL && is_slot_barrier(LLVMGetCalledValue(i)) {
                    let mut p = LLVMGetOperand(i, 0);
                    while !LLVMIsAInstruction(p).is_null() && LLVMGetInstructionOpcode(p) == GEP {
                        p = LLVMGetOperand(p, 0);
                    }
                    if !LLVMIsAInstruction(p).is_null() && LLVMGetInstructionOpcode(p) == ALLOCA {
                        LLVMInstructionEraseFromParent(i);
                        dropped = true;
                    }
                }
                i = next;
            }
            b = LLVMGetNextBasicBlock(b);
        }
        // LLVM 18's pass of implicit null checks crashes in alias analysis on some functions after this (modules of
        // go-sql-driver/mysql and gohugoio/hugo): their checks of nil stay explicit.
        if dropped {
            let mut b = LLVMGetFirstBasicBlock(f);
            while !b.is_null() {
                let t = LLVMGetBasicBlockTerminator(b);
                if !t.is_null() && !LLVMGetMetadata(t, implicit).is_null() {
                    LLVMSetMetadata(t, implicit, std::ptr::null_mut());
                }
                b = LLVMGetNextBasicBlock(b);
            }
        }
        f = LLVMGetNextFunction(f);
    }
}
unsafe fn is_slot_barrier(callee: Ref) -> bool {
    let mut n = 0;
    let name = LLVMGetValueName2(callee, &mut n);
    std::slice::from_raw_parts(name.cast::<u8>(), n) == b"rt_gcwb2"
}

struct Block {
    succ: Vec<usize>,
    pred: Vec<usize>,
    /// A call that can stop the goroutine; rather that of the poll.
    stop: Option<(Ref, bool)>,
    /// Computations of addresses.
    geps: Vec<Ref>,
}

/// The strongly connected parts with a cycle of the graph formed by `nodes` without the edges to `cut`.
fn cycles(blocks: &[Block], nodes: &[usize], cut: Option<usize>) -> Vec<Vec<usize>> {
    let inside: HashSet<usize> = nodes.iter().copied().collect();
    let next = |n: usize| blocks[n].succ.iter().copied().filter(|s| inside.contains(s) && Some(*s) != cut);
    // Tarjan's algorithm with a stack of its own, since functions can be huge.
    let (mut index, mut low): (HashMap<usize, usize>, HashMap<usize, usize>) = Default::default();
    let (mut stack, mut on_stack, mut out) = (vec![], HashSet::new(), vec![]);
    for root in nodes {
        if index.contains_key(root) {
            continue;
        }
        let mut work = vec![(*root, 0)];
        while let Some((n, i)) = work.pop() {
            if i == 0 {
                let k = index.len();
                index.insert(n, k);
                low.insert(n, k);
                stack.push(n);
                on_stack.insert(n);
            }
            let mut again = false;
            for (j, s) in next(n).enumerate().skip(i) {
                if !index.contains_key(&s) {
                    work.push((n, j + 1));
                    work.push((s, 0));
                    again = true;
                    break;
                }
                if on_stack.contains(&s) {
                    let l = low[&n].min(index[&s]);
                    low.insert(n, l);
                }
            }
            if again {
                continue;
            }
            if low[&n] == index[&n] {
                let at = stack.iter().rposition(|s| *s == n).unwrap();
                let part = stack.split_off(at);
                on_stack.retain(|s| !part.contains(s));
                if part.len() > 1 || next(n).any(|s| s == n) {
                    out.push(part);
                }
            }
            if let Some((p, _)) = work.last() {
                let l = low[p].min(low[&n]);
                low.insert(*p, l);
            }
        }
    }
    out
}

pub(crate) unsafe fn run(module: Ref, context: Ref) {
    let builder = LLVMCreateBuilderInContext(context);
    let mut f = LLVMGetFirstFunction(module);
    while !f.is_null() {
        function(f, context, builder);
        f = LLVMGetNextFunction(f);
    }
    LLVMDisposeBuilder(builder);
}

unsafe fn function(f: Ref, context: Ref, builder: Ref) {
    let mut numbers: HashMap<Ref, usize> = HashMap::new();
    let mut list = vec![];
    let mut b = LLVMGetFirstBasicBlock(f);
    while !b.is_null() {
        numbers.insert(b, list.len());
        list.push(b);
        b = LLVMGetNextBasicBlock(b);
    }
    let mut blocks: Vec<Block> = list
        .iter()
        .map(|b| {
            let t = LLVMGetBasicBlockTerminator(*b);
            let succ = (0..LLVMGetNumSuccessors(t)).map(|i| numbers[&LLVMGetSuccessor(t, i)]).collect();
            let mut r = Block { succ, pred: vec![], stop: None, geps: vec![] };
            let mut i = LLVMGetFirstInstruction(*b);
            while !i.is_null() {
                match LLVMGetInstructionOpcode(i) {
                    GEP => {
                        // Fields at fixed places are inside of the object, unless the address moves through it.
                        let pointer = LLVMGetOperand(i, 0);
                        let moves = !LLVMIsAInstruction(pointer).is_null() && LLVMGetInstructionOpcode(pointer) == PHI;
                        if moves || (1..LLVMGetNumOperands(i)).any(|k| LLVMIsAConstant(LLVMGetOperand(i, k as c_uint)).is_null()) {
                            r.geps.push(i);
                        }
                    }
                    CALL if LLVMIsAIntrinsicInst(i).is_null() => {
                        let callee = LLVMGetCalledValue(i);
                        if LLVMIsAInlineAsm(callee).is_null() {
                            let mut n = 0;
                            let name = LLVMGetValueName2(callee, &mut n);
                            let poll = std::slice::from_raw_parts(name.cast::<u8>(), n) == b"rt_poll";
                            if poll || r.stop.is_none() {
                                r.stop = Some((i, poll));
                            }
                        }
                    }
                    _ => {}
                }
                i = LLVMGetNextInstruction(i);
            }
            r
        })
        .collect();
    for i in 0..blocks.len() {
        for s in blocks[i].succ.clone() {
            blocks[s].pred.push(i);
        }
    }
    // Loops, from outer to inner ones: without the edges to its header, a loop falls apart into those in it.
    let all: Vec<usize> = (0..blocks.len()).collect();
    // With each loop go the bases that one around it uses already.
    let mut work: Vec<_> = cycles(&blocks, &all, None).into_iter().map(|b| (b, Rc::new(HashSet::new()))).collect();
    while let Some((body, mut kept)) = work.pop() {
        let inside: HashSet<usize> = body.iter().copied().collect();
        let entered = |n: &usize| blocks[*n].pred.iter().any(|p| !inside.contains(p));
        // Goto can make loops with several entries; any of them will do.
        let stops = body.iter().filter_map(|n| blocks[*n].stop);
        // Without a stop there is none in the inner loops either.
        let Some((stop, _)) = stops.max_by_key(|s| s.1) else { continue };
        let is_inside = |v: Ref| !LLVMIsAInstruction(v).is_null() && inside.contains(&numbers[&LLVMGetInstructionParent(v)]);
        let mut bases = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut open: Vec<Ref> = body.iter().flat_map(|n| blocks[*n].geps.iter().copied()).collect();
        while let Some(v) = open.pop() {
            if !seen.insert(v) || !LLVMIsAConstant(v).is_null() {
                continue;
            }
            let op = if LLVMIsAInstruction(v).is_null() { 0 } else { LLVMGetInstructionOpcode(v) };
            match op {
                // Outside of the loop, too: this may already be the address of the end.
                GEP => open.push(LLVMGetOperand(v, 0)),
                PHI if is_inside(v) => (0..LLVMCountIncoming(v)).for_each(|i| open.push(LLVMGetIncomingValue(v, i))),
                SELECT if is_inside(v) => open.extend([LLVMGetOperand(v, 1), LLVMGetOperand(v, 2)]),
                ALLOCA => {}
                _ if is_inside(v) => {}
                _ if kept.contains(&v) => {}
                _ => drop(bases.insert(v)),
            }
        }
        if !bases.is_empty() {
            kept = Rc::new(kept.iter().chain(&bases).copied().collect());
        }
        for base in bases {
            let at = LLVMGetNextInstruction(stop);
            if at.is_null() {
                continue;
            }
            let mut params = [LLVMTypeOf(base)];
            let ty = LLVMFunctionType(LLVMVoidTypeInContext(context), params.as_mut_ptr(), 1, 0);
            // In a register: the constraint X would be satisfied with nothing at all.
            let class = if LLVMGetTypeKind(params[0]) == VECTOR { c"x" } else { c"r" };
            let asm = LLVMGetInlineAsm(ty, c"".as_ptr(), 0, class.as_ptr(), 1, 1, 0, 0, 0);
            LLVMPositionBuilderBefore(builder, at);
            LLVMBuildCall2(builder, ty, asm, [base].as_mut_ptr(), 1, c"".as_ptr());
        }
        let header = body.iter().copied().filter(entered).min();
        if let Some(h) = header {
            work.extend(cycles(&blocks, &body, Some(h)).into_iter().map(|b| (b, kept.clone())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nested_loops() {
        // 0 -> 1 -> 2 -> 2, 2 -> 1, 1 -> 3
        let succ = [vec![1], vec![2, 3], vec![2, 1], vec![]];
        let blocks: Vec<_> = succ.into_iter().map(|succ| Block { succ, pred: vec![], stop: None, geps: vec![] }).collect();
        let mut outer = cycles(&blocks, &[0, 1, 2, 3], None);
        assert_eq!(outer.len(), 1);
        outer[0].sort();
        assert_eq!(outer[0], [1, 2]);
        assert_eq!(cycles(&blocks, &outer[0], Some(1)), [vec![2]]);
    }
}
