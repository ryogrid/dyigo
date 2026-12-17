//! Functions whose callers are all known: called only by static calls that are visible in TIR (design/o5/05). Interprocedural
//! analyses may then change what they assume about their parameters and results.

use crate::*;

/// For each function: are all its callers static calls (`Callee::Static`) in the bodies of the program?
pub fn known_callers(p: &Program) -> Vec<bool> {
    let n = p.funcs.len();
    let mut ok = vec![true; n];
    let no = |f: FuncId, ok: &mut Vec<bool>| ok[f as usize] = false;
    for f in p.hooks.iter().chain(&p.called).chain([&p.start]) {
        no(*f, &mut ok);
    }
    for list in p.methods.values() {
        for m in list {
            for f in [m.func, m.direct].into_iter().flatten() {
                no(f, &mut ok);
            }
        }
    }
    fn data(d: &Data, out: &mut dyn FnMut(FuncId)) {
        match d {
            Data::Func(f) => out(*f),
            Data::Aggregate(v) => v.iter().for_each(|(_, x)| data(x, out)),
            Data::Iface(_, x) => data(x, out),
            _ => {}
        }
    }
    for g in &p.globals {
        data(&g.init, &mut |f| ok[f as usize] = false);
    }
    for (i, f) in p.funcs.iter().enumerate() {
        if f.external || f.abi0.is_some() || f.abi0_entry.is_some() || f.c_frame || f.outer.is_none() && f.name == "main.main" {
            ok[i] = false;
        }
        // Values of functions, and calls through them.
        fn expr(e: &Expr, out: &mut dyn FnMut(FuncId)) {
            if let ExprKind::Func(g) | ExprKind::Closure(g) = e.kind {
                out(g);
            }
            e.children(&mut |x| expr(x, out));
        }
        walk(&f.body, &mut |s| {
            if let Stmt::Call { callee: Callee::Known(g, _), .. } | Stmt::DeferCallee(Callee::Known(g, _)) = s {
                ok[*g as usize] = false;
            }
            if let Stmt::Forward { wrapper, .. } = s {
                ok[*wrapper as usize] = false;
            }
            s.exprs(&mut |e| expr(e, &mut |g| ok[g as usize] = false));
        });
    }
    ok
}

/// A literal that the same parameter receives at every call, as a string for comparison.
fn literal(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Zero | ExprKind::Bool(_) | ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Str(_) => Some(format!("{}:{:?}", e.ty, e.kind)),
        _ => None,
    }
}

/// For each function whose callers are all known and which has calls: the parameters that receive the same literal at every call,
/// with that literal.
pub fn constant_args(p: &Program, known: &[bool]) -> Vec<Vec<Option<Expr>>> {
    let mut seen: Vec<Vec<Option<Option<(String, Expr)>>>> = p.funcs.iter().map(|f| vec![None; f.params.len()]).collect();
    for f in &p.funcs {
        walk(&f.body, &mut |s| {
            let Stmt::Call { callee: Callee::Static(g), args, .. } = s else { return };
            if !known[*g as usize] {
                return;
            }
            for (i, a) in args.iter().enumerate() {
                let Some(slot) = seen[*g as usize].get_mut(i) else { continue };
                let this = literal(a).map(|l| (l, a.clone()));
                *slot = match (slot.take(), this) {
                    (None, x) => Some(x),
                    (Some(Some((l, e))), Some((m, _))) if l == m => Some(Some((l, e))),
                    _ => Some(None),
                };
            }
        });
    }
    seen.into_iter().map(|v| v.into_iter().map(|x| x.flatten().map(|(_, e)| e)).collect()).collect()
}
