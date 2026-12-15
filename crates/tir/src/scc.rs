//! Groups of functions that have to be treated together, callees first.
//! Oracle: cmd/compile/internal/ir/scc.go.

use crate::*;

/// Calls `out` for the functions that `f` calls or refers to.
pub fn callees(f: &Func, out: &mut dyn FnMut(FuncId)) {
    callees_with(f, true, out)
}
/// Without `code_ptrs`, the functions only compared with the code of a func value (by devirtualisation) are no edges.
fn callees_with(f: &Func, code_ptrs: bool, out: &mut dyn FnMut(FuncId)) {
    fn expr(e: &Expr, code_ptrs: bool, out: &mut dyn FnMut(FuncId)) {
        if let ExprKind::Func(f) | ExprKind::Closure(f) = e.kind {
            out(f);
        }
        if let (false, ExprKind::CodePtr(x)) = (code_ptrs, &e.kind) {
            if matches!(x.kind, ExprKind::Func(_)) {
                return;
            }
        }
        e.children(&mut |x| expr(x, code_ptrs, out));
    }
    walk(&f.body, &mut |s| {
        s.exprs(&mut |e| expr(e, code_ptrs, out));
        if let Stmt::Call { callee: Callee::Static(f), .. } | Stmt::DeferCallee(Callee::Static(f)) = s {
            out(*f);
        }
    });
    if !f.captures.is_empty() {
        f.outer.into_iter().for_each(out);
    }
}

/// The strongly connected components of the graph of calls and references. A closure with
/// captured variables is in the component of the function around it.
pub fn components(funcs: &[Func]) -> Vec<Vec<FuncId>> {
    components_with(funcs, true)
}
/// For the inliner: without the edges of comparisons of code pointers, which would put an iterator into the component of the function
/// whose loop body it calls (design/o3/07-range-func-iterators.md). Only the order changes: such calls are never inlined.
pub fn components_for_inlining(funcs: &[Func]) -> Vec<Vec<FuncId>> {
    components_with(funcs, false)
}
fn components_with(funcs: &[Func], code_ptrs: bool) -> Vec<Vec<FuncId>> {
    let edges: Vec<Vec<FuncId>> = funcs
        .iter()
        .map(|f| {
            let mut out = vec![];
            callees_with(f, code_ptrs, &mut |g| out.push(g));
            out.sort();
            out.dedup();
            out
        })
        .collect();

    // Tarjan's algorithm with an explicit stack.
    const NEW: u32 = u32::MAX;
    let n = funcs.len();
    let (mut index, mut low, mut on_stack) = (vec![NEW; n], vec![0; n], vec![false; n]);
    let (mut stack, mut out, mut next) = (vec![], vec![], 0);
    for start in 0..n {
        if index[start] != NEW {
            continue;
        }
        let mut work = vec![(start, 0)];
        while let Some((f, i)) = work.pop() {
            if i == 0 {
                (index[f], low[f]) = (next, next);
                next += 1;
                stack.push(f as FuncId);
                on_stack[f] = true;
            } else {
                let done = edges[f][i - 1] as usize;
                low[f] = low[f].min(low[done]);
            }
            let mut i = i;
            let mut descended = false;
            while let Some(g) = edges[f].get(i).map(|g| *g as usize) {
                i += 1;
                if index[g] == NEW {
                    work.extend([(f, i), (g, 0)]);
                    descended = true;
                    break;
                }
                if on_stack[g] {
                    low[f] = low[f].min(index[g]);
                }
            }
            if !descended && low[f] == index[f] {
                let at = stack.iter().rposition(|g| *g as usize == f).unwrap();
                let mut c = stack.split_off(at);
                c.iter().for_each(|g| on_stack[*g as usize] = false);
                c.sort();
                out.push(c);
            }
        }
    }
    out
}
