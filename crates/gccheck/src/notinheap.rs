//! Types that Go must not allocate, in variables and allocations: `newLoc` of
//! escape/graph.go and the errors of walk/builtin.go and walk/assign.go.

use crate::is_not_in_heap;
use crate::walk::{self, Node};
use dyigo_syntax::ast::*;
use dyigo_syntax::{Error, Pos};
use dyigo_types2::{BuiltinId, Checker, ObjKind, Ty, Type};

pub fn check(c: &mut Checker, files: &[&'static File]) -> Vec<Error> {
    let mut errors = vec![];
    // All such types come from this package.
    if !c.pkg_map.contains_key("internal/runtime/sys") {
        return errors;
    }
    walk::files(files, &mut |n| {
        match n {
            Node::Decl(Decl::Func(d), _) => {
                if d.body.is_some() {
                    d.recv.iter().chain(&d.sig.params).chain(&d.sig.results).for_each(|p| variable(c, p.name.as_ref(), &mut errors));
                }
            }
            Node::Decl(Decl::Var(v), true) => v.names.iter().for_each(|n| variable(c, Some(n), &mut errors)),
            Node::Stmt(Stmt { kind: StmtKind::Define { lhs, .. }, .. }) => lhs.iter().for_each(|e| defined(c, e.pos, &mut errors)),
            Node::Stmt(Stmt { kind: StmtKind::Range { key, value, define: true, .. }, .. }) => {
                key.iter().chain(value).for_each(|e| defined(c, e.pos, &mut errors))
            }
            Node::Expr(e) => expr(c, e, &mut errors),
            _ => {}
        }
        true
    });
    errors
}

fn variable(c: &mut Checker, name: Option<&Ident>, errors: &mut Vec<Error>) {
    name.iter().filter(|n| n.name != "_").for_each(|n| defined(c, n.pos, errors));
}

/// The variable declared at `pos`, if any.
fn defined(c: &mut Checker, pos: Pos, errors: &mut Vec<Error>) {
    let Some(o) = c.info.defs.get(&pos).copied().filter(|o| o.is_some() && c.is_var(*o) && &*c.obj(*o).name != "_") else { return };
    let t = c.obj_type(o);
    if is_not_in_heap(c, t) {
        errors.push(Error { pos, msg: format!("{} is incomplete (or unallocatable); stack allocation disallowed", name(c, t)) });
    }
}

fn expr(c: &mut Checker, e: &'static Expr, errors: &mut Vec<Error>) {
    let t = match &e.kind {
        ExprKind::FuncLit { sig, .. } => {
            sig.params.iter().chain(&sig.results).for_each(|p| variable(c, p.name.as_ref(), errors));
            return;
        }
        ExprKind::Unary(UnOp::Addr, x) if matches!(x.kind, ExprKind::CompositeLit { .. }) => x,
        ExprKind::Call { fun, .. } => {
            let ExprKind::Ident(_) = fun.kind else { return };
            let builtin = c.info.uses.get(&fun.pos).map(|o| c.obj(*o).kind.clone());
            if !matches!(builtin, Some(ObjKind::Builtin(BuiltinId::New | BuiltinId::Make | BuiltinId::Append))) {
                return;
            }
            e
        }
        _ => return,
    };
    let Some(t) = c.info.types.get(&t.id).map(|t| t.typ) else { return };
    let u = c.underlying(t);
    let t = match c.ty(u) {
        Type::Pointer(t) | Type::Slice(t) if matches!(e.kind, ExprKind::Call { .. }) => *t,
        _ => t,
    };
    if is_not_in_heap(c, t) {
        // The oracle's position of a call is the parenthesis.
        let pos = if let ExprKind::Call { fun, .. } = &e.kind { fun.pos + c.es(fun).len() as Pos } else { e.pos };
        errors.push(Error { pos, msg: format!("{} can't be allocated in Go; it is incomplete (or unallocatable)", name(c, t)) });
    }
}

fn name(c: &mut Checker, t: Ty) -> String {
    let t = c.unalias(t);
    c.ts(t)
}
