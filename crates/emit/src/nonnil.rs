//! Parameters that a function dereferences before it can return: after a call of it returns, the arguments passed for them are not
//! nil, since a nil one would have panicked, and a panic never resumes after the call (design/o5/04-non-nil-parameters.md).

use dyigo_tir::*;

/// For each function and parameter: is it dereferenced on every path before the function can return?
pub(crate) fn checked_on_entry(p: &Program, funcs: &[Func]) -> Vec<Vec<bool>> {
    let mut out: Vec<Vec<bool>> = funcs.iter().map(|f| vec![false; f.params.len()]).collect();
    // Callees first; calls within a component do not count.
    for c in components(funcs) {
        for f in &c {
            let x = &funcs[*f as usize];
            if x.external {
                continue;
            }
            let found = scan(p, x, &out, &c);
            out[*f as usize] = found;
        }
    }
    out
}

fn scan(p: &Program, f: &Func, done: &[Vec<bool>], component: &[FuncId]) -> Vec<bool> {
    let candidates: Vec<Option<VarId>> = f
        .params
        .iter()
        .map(|v| {
            let x = &p.vars[*v as usize];
            let pointer = matches!(p.types.ukind(x.ty), Kind::Pointer(e) if p.types.size_align(*e).0 > 0);
            (pointer && !x.reassigned && !x.by_ref()).then_some(*v)
        })
        .collect();
    let mut found = vec![false; f.params.len()];
    if candidates.iter().all(Option::is_none) {
        return found;
    }
    let mark = |v: VarId, found: &mut Vec<bool>| {
        if let Some(i) = candidates.iter().position(|c| *c == Some(v)) {
            found[i] = true;
        }
    };
    for s in &f.body {
        if matches!(
            s,
            Stmt::If(..) | Stmt::Loop { .. } | Stmt::Block { .. } | Stmt::Inlined { .. } | Stmt::Label(_) | Stmt::Goto(_) | Stmt::Break(_)
                | Stmt::Continue(_) | Stmt::Return | Stmt::Select { .. } | Stmt::Defer { .. } | Stmt::Go(_) | Stmt::Recover { .. }
        ) {
            break;
        }
        s.exprs(&mut |e| derefs(e, &mut |v| mark(v, &mut found)));
        if let Stmt::Call { callee: Callee::Static(g), args, .. } = s {
            if !component.contains(g) {
                for (i, a) in args.iter().enumerate() {
                    if let (ExprKind::Var(v), Some(true)) = (&a.kind, done[*g as usize].get(i)) {
                        mark(*v, &mut found);
                    }
                }
            }
        }
    }
    found
}

/// Calls `f` for the variables that `e` dereferences whenever it is evaluated: not under `&`, and not in the right operand of `&&`
/// or `||`.
fn derefs(e: &Expr, f: &mut dyn FnMut(VarId)) {
    match &e.kind {
        ExprKind::Deref(x) => {
            if let ExprKind::Var(v) = x.kind {
                f(v);
            }
            derefs(x, f);
        }
        ExprKind::Addr(_) => {}
        ExprKind::AndAnd(a, _) | ExprKind::OrOr(a, _) => derefs(a, f),
        _ => e.children(&mut |x| derefs(x, f)),
    }
}
