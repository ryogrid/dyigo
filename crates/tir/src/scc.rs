//! Groups of functions that have to be treated together, callees first.
//! Oracle: cmd/compile/internal/ir/scc.go.

use crate::*;

/// Calls `out` for the functions that `f` calls or refers to.
pub fn callees(f: &Func, out: &mut dyn FnMut(FuncId)) {
    fn expr(e: &Expr, out: &mut dyn FnMut(FuncId)) {
        if let ExprKind::Func(f) | ExprKind::Closure(f) = e.kind {
            out(f);
        }
        e.children(&mut |x| expr(x, out));
    }
    walk(&f.body, &mut |s| {
        s.exprs(&mut |e| expr(e, out));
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
    let edges: Vec<Vec<FuncId>> = funcs
        .iter()
        .map(|f| {
            let mut out = vec![];
            callees(f, &mut |g| out.push(g));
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
