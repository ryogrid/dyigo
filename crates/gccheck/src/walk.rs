//! Preorder traversal of syntax trees, including the expressions that denote types.

use dyigo_syntax::ast::*;

#[derive(Clone, Copy)]
pub enum Node {
    /// `true` for declarations in functions.
    Decl(&'static Decl, bool),
    Stmt(&'static Stmt),
    Expr(&'static Expr),
}

/// Returns whether the children are to be visited.
pub type Visit<'a> = &'a mut dyn FnMut(Node) -> bool;

pub fn files(list: &[&'static File], f: Visit) {
    list.iter().flat_map(|f| &f.decls).for_each(|d| decl(d, false, f));
}

pub fn decl(d: &'static Decl, local: bool, f: Visit) {
    if !f(Node::Decl(d, local)) {
        return;
    }
    match d {
        Decl::Const(s) | Decl::Var(s) => s.ty.iter().chain(&s.values).for_each(|e| expr(e, f)),
        Decl::Type(t) => {
            t.tparams.iter().for_each(|p| expr(&p.constraint, f));
            expr(&t.ty, f);
        }
        Decl::Func(d) => {
            d.recv.iter().for_each(|p| expr(&p.ty, f));
            d.tparams.iter().for_each(|p| expr(&p.constraint, f));
            signature(&d.sig, f);
            d.body.iter().for_each(|b| stmts(&b.stmts, f));
        }
    }
}

fn signature(s: &'static FuncType, f: Visit) {
    s.params.iter().chain(&s.results).for_each(|p| expr(&p.ty, f));
}

pub fn stmts(list: &'static [Stmt], f: Visit) {
    list.iter().for_each(|s| stmt(s, f));
}

pub fn stmt(s: &'static Stmt, f: Visit) {
    use StmtKind::*;
    if !f(Node::Stmt(s)) {
        return;
    }
    match &s.kind {
        Empty | Break(_) | Continue(_) | Goto(_) | Fallthrough => {}
        Expr(x) | IncDec(x, _) | Go(x) | Defer(x) => expr(x, f),
        Send(x, y) => [x, y].into_iter().for_each(|x| expr(x, f)),
        Assign { lhs, rhs, .. } | Define { lhs, rhs } => lhs.iter().chain(rhs).for_each(|x| expr(x, f)),
        Return(v) => v.iter().for_each(|x| expr(x, f)),
        Block(b) => stmts(&b.stmts, f),
        If { init, cond, then, els } => {
            init.iter().for_each(|s| stmt(s, f));
            expr(cond, f);
            stmts(&then.stmts, f);
            els.iter().for_each(|s| stmt(s, f));
        }
        Switch { init, tag, cases } => {
            init.iter().for_each(|s| stmt(s, f));
            tag.iter().for_each(|x| expr(x, f));
            clauses(cases, f);
        }
        TypeSwitch { init, x, cases, .. } => {
            init.iter().for_each(|s| stmt(s, f));
            expr(x, f);
            clauses(cases, f);
        }
        Select(cases) => {
            for c in cases {
                c.comm.iter().for_each(|s| stmt(s, f));
                stmts(&c.body, f);
            }
        }
        For { init, cond, post, body } => {
            init.iter().for_each(|s| stmt(s, f));
            cond.iter().for_each(|x| expr(x, f));
            post.iter().for_each(|s| stmt(s, f));
            stmts(&body.stmts, f);
        }
        Range { key, value, extra, x, body, .. } => {
            key.iter().chain(value).chain(extra).chain([x]).for_each(|x| expr(x, f));
            stmts(&body.stmts, f);
        }
        Labeled(_, s) => stmt(s, f),
        Decl(d) => d.iter().for_each(|d| decl(d, true, f)),
    }
}

fn clauses(cases: &'static [CaseClause], f: Visit) {
    for c in cases {
        c.exprs.iter().flatten().for_each(|x| expr(x, f));
        stmts(&c.body, f);
    }
}

pub fn expr(e: &'static Expr, f: Visit) {
    use ExprKind::*;
    if !f(Node::Expr(e)) {
        return;
    }
    match &e.kind {
        CompositeLit { ty, elems } => {
            ty.iter().for_each(|t| expr(t, f));
            elems.iter().for_each(|e| {
                e.key.iter().for_each(|k| expr(k, f));
                expr(&e.value, f);
            });
        }
        FuncLit { sig, body } => {
            signature(sig, f);
            stmts(&body.stmts, f);
        }
        TypeAssert(x, t) => {
            expr(x, f);
            t.iter().for_each(|t| expr(t, f));
        }
        ArrayType(n, t) => {
            if let ArrayLen::Expr(n) = n {
                expr(n, f);
            }
            expr(t, f);
        }
        SliceType(t) | ChanType(_, t) => expr(t, f),
        MapType(k, v) => [k, v].into_iter().for_each(|t| expr(t, f)),
        StructType(fields) => fields.iter().for_each(|x| expr(&x.ty, f)),
        ExprKind::FuncType(sig) => signature(sig, f),
        InterfaceType(elems) => elems.iter().for_each(|x| match x {
            InterfaceElem::Method(_, sig) => signature(sig, f),
            InterfaceElem::Embedded(t) => expr(t, f),
        }),
        _ => operands(e, f),
    }
}

fn operands(e: &'static Expr, f: Visit) {
    use ExprKind::*;
    match &e.kind {
        Paren(x) | Selector(x, _) | Star(x) | Unary(_, x) => expr(x, f),
        Index(x, v) => std::iter::once(&**x).chain(v).for_each(|x| expr(x, f)),
        Slice(x, p) => std::iter::once(x).chain(p.iter().flatten()).for_each(|x| expr(x, f)),
        Call { fun, args, .. } => std::iter::once(&**fun).chain(args).for_each(|x| expr(x, f)),
        Binary(_, x, y) => [x, y].into_iter().for_each(|x| expr(x, f)),
        _ => {}
    }
}
