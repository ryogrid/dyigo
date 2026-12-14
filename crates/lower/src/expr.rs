//! Expressions. Lowering an expression pushes the calls and other effects it
//! contains as statements and returns what remains.

use crate::{Lower, TE};
use dyigo_syntax::ast::{self, Element, ExprKind as A};
use dyigo_syntax::parser::unparen;
use dyigo_tir::types::INVALID;
use dyigo_tir::*;
use dyigo_types2 as t2;
use dyigo_types2::{ObjKind, SelectionKind, E};

/// The untyped nil; `convert` gives it a type.
fn nil() -> TE {
    TE::zero(INVALID)
}

pub(crate) fn not(e: TE) -> TE {
    match e.kind {
        ExprKind::Bool(b) => TE::bool(!b),
        _ => TE::new(e.ty, ExprKind::Unary(UnOp::Not, Box::new(e))),
    }
}

/// Does the source expression contain a call or receive?
pub(crate) fn has_call(e: &ast::Expr) -> bool {
    match &e.kind {
        A::Call { .. } | A::Unary(ast::UnOp::Recv, _) => true,
        A::Paren(x) | A::Star(x) | A::Selector(x, _) | A::Unary(_, x) | A::TypeAssert(x, _) => has_call(x),
        A::Index(x, i) => has_call(x) || i.iter().any(has_call),
        A::Binary(_, x, y) => has_call(x) || has_call(y),
        A::Slice(x, p) => has_call(x) || p.iter().flatten().any(|p| has_call(p)),
        A::CompositeLit { elems, .. } => elems.iter().any(|e| has_call(&e.value)),
        _ => false,
    }
}

impl Lower<'_> {
    /// Evaluates `e` for assignment to type `t`.
    pub(crate) fn expr_as(&mut self, e: E, t: Ty) -> TE {
        if let Some(v) = self.tv(e).val.clone() {
            // Not through the default type, which may be too small.
            if self.p.types.basic(t).is_some() {
                return self.constant(&v, t);
            }
        }
        let v = self.expr(e);
        self.convert(v, t)
    }

    /// Implicit conversion.
    pub(crate) fn convert(&mut self, v: TE, t: Ty) -> TE {
        if v.ty == t {
            return v;
        }
        if v.ty == INVALID {
            return TE::zero(t);
        }
        if self.p.types.is_interface(t) && self.p.types.under(v.ty) != self.p.types.under(t) {
            self.need_methods(v.ty);
            return TE::new(t, ExprKind::ToIface(Box::new(v)));
        }
        TE { ty: t, ..v }
    }

    pub(crate) fn expr(&mut self, e: E) -> TE {
        let outer = std::mem::replace(&mut self.at, e.op);
        let mut v = self.expr_at(e);
        self.at = outer;
        if v.pos == 0 {
            v.pos = e.op;
        }
        v
    }
    fn expr_at(&mut self, e: E) -> TE {
        // Existing variables on the left of := have no recorded type.
        if matches!(e.kind, A::Ident(_)) && !self.c.info.types.contains_key(&e.id) {
            return self.named_operand(e);
        }
        let tv = self.tv(e).clone();
        if let Some(v) = &tv.val {
            let t = self.to_c(tv.typ);
            return self.constant(v, t);
        }
        if tv.mode == t2::Mode::NilValue {
            return nil();
        }
        match &e.kind {
            A::Paren(x) => self.expr(x),
            A::Ident(_) | A::Selector(..) if self.object(e).is_some() => self.named_operand(e),
            A::Selector(x, _) => self.selector(e, x),
            A::FuncLit { sig, body } => self.func_lit(e, sig, body),
            A::CompositeLit { elems, .. } => {
                let t = self.to_c(tv.typ);
                if let Kind::Pointer(b) = *self.p.types.ukind(t) {
                    let v = self.composite(b, elems); // elided &T{...}
                    return TE::new(t, ExprKind::New(Box::new(v)));
                }
                self.composite(t, elems)
            }
            A::Index(x, i) => {
                if self.generic_func(x) {
                    return self.expr_func(e);
                }
                let xt = self.type_of(x);
                if let Kind::Map(k, v) = *self.p.types.ukind(xt) {
                    let map = self.expr(x);
                    let key = self.expr_as(&i[0], k);
                    let dst = self.dst(v);
                    self.push(Stmt::MapGet { dst: Some(dst), ok: None, map, key });
                    return self.var(dst);
                }
                let base = self.expr(x);
                let index = self.expr(&i[0]);
                self.index(base, index)
            }
            A::Slice(x, parts) => {
                let t = self.to_c(tv.typ);
                let mut base = self.expr(x);
                if matches!(self.p.types.ukind(base.ty), Kind::Array(..)) {
                    base = self.addr_of(base);
                }
                let mut out = [None, None, None];
                for (o, p) in out.iter_mut().zip(parts) {
                    *o = p.as_deref().map(|p| Box::new(self.expr(p)));
                }
                TE::new(t, ExprKind::Slice(Box::new(base), out))
            }
            A::TypeAssert(x, _) => {
                let x = self.expr(x);
                let t = self.to_c(tv.typ);
                let dst = self.dst(t);
                self.push(Stmt::TypeAssert { dst: Some(dst), ok: None, x });
                self.var(dst)
            }
            A::Call { .. } => self.call(e).into_iter().next().unwrap_or_else(nil),
            A::Star(x) => self.expr(x).deref(&self.p.types),
            A::Unary(op, x) => self.unary(e, *op, x),
            A::Binary(op, x, y) => self.binary(e, *op, x, y),
            k => unreachable!("expression {k:?}"),
        }
    }

    /// Element of a slice, string, array or pointer to array.
    pub(crate) fn index(&mut self, base: TE, index: TE) -> TE {
        let base = if self.p.types.elem_of_ptr(base.ty).is_some() { base.deref(&self.p.types) } else { base };
        let et = match self.p.types.ukind(base.ty) {
            Kind::Slice(e) | Kind::Array(_, e) => *e,
            _ => Basic::Uint8.ty(),
        };
        TE::new(et, ExprKind::Index(Box::new(base), Box::new(index)))
    }

    /// An identifier or qualified identifier.
    fn named_operand(&mut self, e: E) -> TE {
        let o = self.object(e).unwrap();
        match self.c.obj(o).kind {
            ObjKind::Var { kind: t2::VarKind::PackageVar, .. } => {
                let g = self.global(o);
                TE::new(self.p.globals[g as usize].ty, ExprKind::Global(g))
            }
            ObjKind::Var { .. } => match self.vars.get(&o) {
                Some(v) => self.var(*v),
                None => panic!("variable {} used before its declaration", self.c.name(o)),
            },
            ObjKind::Func { .. } => self.expr_func(e),
            ref k => unreachable!("operand {k:?}"),
        }
    }

    /// Follows embedded fields.
    pub(crate) fn walk(&mut self, mut v: TE, path: &[usize]) -> TE {
        for i in path {
            if self.p.types.elem_of_ptr(v.ty).is_some() {
                v = v.deref(&self.p.types);
            }
            v = v.field(&self.p.types, *i);
        }
        v
    }

    fn selector(&mut self, e: E, x: E) -> TE {
        let sel = self.c.info.selections[&e.id].clone();
        match sel.kind {
            SelectionKind::FieldVal => {
                let v = self.expr(x);
                self.walk(v, &sel.index)
            }
            SelectionKind::MethodVal => self.method_value(e, x, &sel),
            SelectionKind::MethodExpr => self.method_expr(e, x, &sel),
        }
    }

    // ---- composite literals

    fn composite(&mut self, t: Ty, elems: &'static [Element]) -> TE {
        match self.p.types.ukind(t).clone() {
            Kind::Struct(fields) => {
                let mut out = vec![];
                for (i, e) in elems.iter().enumerate() {
                    let path = match &e.key {
                        Some(k) => {
                            let A::Ident(n) = &k.kind else { unreachable!() };
                            let o = self.c.info.uses[&k.pos];
                            let name = self.obj_name(o);
                            match fields.iter().position(|f| f.name == name) {
                                Some(i) => vec![i],
                                // A promoted field (Go 1.27).
                                None => self.find(t, &name).unwrap_or_else(|| panic!("no field {n}")).0,
                            }
                        }
                        None => vec![i],
                    };
                    let mut ft = t;
                    for i in &path {
                        let Kind::Struct(f) = self.p.types.ukind(ft) else { unreachable!() };
                        ft = f[*i].ty;
                    }
                    let v = self.expr_as(&e.value, ft);
                    if dyigo_tir::types::unqualified(&fields[path[0]].name) == "_" {
                        // Blank fields stay zero. Oracle: fixedlit in cmd/compile/internal/walk/complit.go.
                        if !v.is_const() {
                            self.push(Stmt::Assign(None, v));
                        }
                        continue;
                    }
                    self.set_path(&mut out, t, &path, v);
                }
                TE::new(t, ExprKind::Aggregate(out))
            }
            Kind::Array(_, et) => {
                let (out, _) = self.elements(et, elems);
                TE::new(t, ExprKind::Aggregate(out))
            }
            Kind::Slice(et) => {
                let (out, n) = self.elements(et, elems);
                TE::new(t, ExprKind::SliceLit(n, out))
            }
            Kind::Map(k, v) => {
                let m = self.dst(t);
                let hint = Some(TE::int(Basic::Int.ty(), elems.len() as i64));
                self.push(Stmt::MakeMap { dst: m, hint, mem: Storage::Heap });
                for e in elems {
                    let key = self.expr_as(e.key.as_ref().unwrap(), k);
                    let value = self.expr_as(&e.value, v);
                    let map = self.var(m);
                    self.push(Stmt::MapSet { map, key, value });
                }
                self.var(m)
            }
            k => unreachable!("composite literal of {k:?}"),
        }
    }
    /// Inserts `v` into nested aggregates.
    fn set_path(&mut self, out: &mut Vec<(i64, TE)>, t: Ty, path: &[usize], v: TE) {
        let i = path[0] as i64;
        if path.len() == 1 {
            out.push((i, v));
            return;
        }
        let Kind::Struct(f) = self.p.types.ukind(t) else { unreachable!() };
        let ft = f[path[0]].ty;
        if !out.iter().any(|x| x.0 == i) {
            out.push((i, TE::new(ft, ExprKind::Aggregate(vec![]))));
        }
        let slot = out.iter_mut().find(|x| x.0 == i).unwrap();
        let ExprKind::Aggregate(mut inner) = std::mem::replace(&mut slot.1.kind, ExprKind::Zero) else { unreachable!() };
        self.set_path(&mut inner, ft, &path[1..], v);
        out.iter_mut().find(|x| x.0 == i).unwrap().1.kind = ExprKind::Aggregate(inner);
    }
    fn elements(&mut self, et: Ty, elems: &'static [Element]) -> (Vec<(i64, TE)>, i64) {
        let (mut i, mut max, mut out) = (0i64, 0i64, vec![]);
        for e in elems {
            if let Some(k) = &e.key {
                let v = self.tv(k).val.clone().expect("constant index");
                let ExprKind::Int(v) = self.constant(&v, Basic::Int.ty()).kind else { unreachable!() };
                i = i64::try_from(v).expect("index fits");
            }
            let v = self.expr_as(&e.value, et);
            out.push((i, v));
            i += 1;
            max = max.max(i);
        }
        (out, max)
    }

    // ---- operators

    fn unary(&mut self, e: E, op: ast::UnOp, x: E) -> TE {
        let t = self.type_of(e);
        let op = match op {
            ast::UnOp::Addr => {
                let v = self.expr(x);
                if matches!(unparen(x).kind, A::CompositeLit { .. }) {
                    return TE::new(t, ExprKind::New(Box::new(v)));
                }
                let a = self.addr_of(v);
                return TE::new(t, a.kind);
            }
            ast::UnOp::Recv => {
                let chan = self.expr(x);
                let dst = self.dst(t);
                self.push(Stmt::Recv { dst: Some(dst), ok: None, chan });
                return self.var(dst);
            }
            ast::UnOp::Plus => return self.expr_as(x, t),
            ast::UnOp::Not => UnOp::Not,
            ast::UnOp::Compl => UnOp::Compl,
            ast::UnOp::Neg => UnOp::Neg,
            ast::UnOp::Tilde => unreachable!(),
        };
        let v = self.expr_as(x, t);
        TE::new(t, ExprKind::Unary(op, Box::new(v)))
    }

    fn binary(&mut self, e: E, op: ast::BinOp, x: E, y: E) -> TE {
        use ast::BinOp as B;
        let t = self.type_of(e);
        if matches!(op, B::LAnd | B::LOr) {
            let and = op == B::LAnd;
            let a = self.expr_as(x, t);
            self.begin();
            let b = self.expr_as(y, t);
            let pre = self.finish();
            if pre.is_empty() {
                let (a, b) = (Box::new(a), Box::new(b));
                return TE::new(t, if and { ExprKind::AndAnd(a, b) } else { ExprKind::OrOr(a, b) });
            }
            // The right side has effects: evaluate it only if needed.
            let r = self.new_var(".t", t);
            self.push(Stmt::Declare(r, a));
            let cond = self.var(r);
            self.begin();
            for s in pre {
                self.push(s);
            }
            self.set_var(r, b);
            let body = self.finish();
            self.push(Stmt::If(if and { cond } else { not(cond) }, body, vec![]));
            return self.var(r);
        }
        if op.is_comparison() {
            let (a, b) = (self.expr(x), self.expr(y));
            let cmp = match op {
                B::Eq => CmpOp::Eq,
                B::Ne => CmpOp::Ne,
                B::Lt => CmpOp::Lt,
                B::Le => CmpOp::Le,
                B::Gt => CmpOp::Gt,
                _ => CmpOp::Ge,
            };
            let r = self.compare(cmp, a, b);
            return TE::new(t, r.kind);
        }
        if op.is_shift() {
            let a = self.expr_as(x, t);
            let n = self.shift_count(y);
            let op = if op == B::Shl { BinOp::Shl } else { BinOp::Shr };
            return TE::new(t, ExprKind::Binary(op, Box::new(a), Box::new(n)));
        }
        if op == B::Add && self.p.types.is_string(t) {
            let mut parts = vec![];
            for x in [x, y] {
                match self.expr_as(x, t) {
                    TE { kind: ExprKind::Concat(v), .. } => parts.extend(v),
                    v => parts.push(v),
                }
            }
            return TE::new(t, ExprKind::Concat(parts));
        }
        let (a, b) = (self.expr_as(x, t), self.expr_as(y, t));
        self.arith(op, a, b)
    }
    /// Constants of any numeric type can be shift counts, if they are integers.
    pub(crate) fn shift_count(&mut self, e: E) -> TE {
        let v = self.expr(e);
        let n = match v.kind {
            ExprKind::Int(_) => return TE::new(Basic::Uint.ty(), v.kind),
            _ if self.p.types.is_integer(v.ty) => return v,
            ExprKind::Float(f) | ExprKind::Complex(f, _) => f as u64,
            _ => return TE::new(Basic::Uint.ty(), ExprKind::Convert(Box::new(v))),
        };
        TE::new(Basic::Uint.ty(), ExprKind::Int(n.into()))
    }
    /// Arithmetic other than short-circuit operators.
    pub(crate) fn arith(&mut self, op: ast::BinOp, a: TE, b: TE) -> TE {
        use ast::BinOp as B;
        let t = a.ty;
        let op = match op {
            B::Add if self.p.types.is_string(t) => return TE::new(t, ExprKind::Concat(vec![a, b])),
            B::Add => BinOp::Add,
            B::Sub => BinOp::Sub,
            B::Mul => BinOp::Mul,
            B::Div => BinOp::Div,
            B::Rem => BinOp::Rem,
            B::And => BinOp::And,
            B::Or => BinOp::Or,
            B::Xor => BinOp::Xor,
            B::AndNot => BinOp::AndNot,
            B::Shl => BinOp::Shl,
            B::Shr => BinOp::Shr,
            _ => unreachable!(),
        };
        TE::new(t, ExprKind::Binary(op, Box::new(a), Box::new(b)))
    }

    pub(crate) fn compare(&mut self, op: CmpOp, a: TE, b: TE) -> TE {
        let bt = Basic::Bool.ty();
        if a.ty == INVALID || b.ty == INVALID {
            let x = if a.ty == INVALID { b } else { a };
            let r = TE::new(bt, ExprKind::IsNil(Box::new(x)));
            return if op == CmpOp::Ne { not(r) } else { r };
        }
        // A concrete operand is converted to the interface type of the other.
        let (ai, bi) = (self.p.types.is_interface(a.ty), self.p.types.is_interface(b.ty));
        let (a, b) = match (ai, bi) {
            (true, false) => {
                let t = a.ty;
                (a, self.convert(b, t))
            }
            (false, true) => {
                let t = b.ty;
                (self.convert(a, t), b)
            }
            (true, true) if self.p.types.under(a.ty) != self.p.types.under(b.ty) => {
                (self.convert(a, types::ANY), self.convert(b, types::ANY))
            }
            _ => (a, b),
        };
        TE::new(bt, ExprKind::Compare(op, Box::new(a), Box::new(b)))
    }

    // ---- conversions and multi-value expressions

    pub(crate) fn conversion(&mut self, x: E, t: Ty) -> TE {
        if let Some(v) = self.tv(x).val.clone() {
            let numeric = |l: &Self, t| {
                l.p.types.is_integer(t) || l.p.types.is_float(t) || l.p.types.is_complex(t)
            };
            let from = self.type_of(x);
            if numeric(self, t) && numeric(self, from) {
                return self.constant(&v, t); // to a type parameter; others are constant
            }
        }
        let v = self.expr(x);
        if v.ty == INVALID || self.p.types.is_interface(t) {
            return self.convert(v, t);
        }
        // The conversion of a float rounds, so that no operations across it can be fused.
        if v.ty == t && !self.p.types.is_float(t) && !self.p.types.is_complex(t) {
            return v;
        }
        TE::new(t, ExprKind::Convert(Box::new(v)))
    }

    /// Evaluates an expression yielding `want` values: a call, or a comma-ok form.
    pub(crate) fn multi(&mut self, e: E, want: usize) -> Vec<TE> {
        let x = unparen(e);
        if want == 1 {
            return vec![self.expr(x)];
        }
        let bt = Basic::Bool.ty();
        let (dst, ok);
        match &x.kind {
            A::Call { .. } => return self.call(x),
            A::Index(m, i) => {
                let mt = self.type_of(m);
                let Kind::Map(k, v) = *self.p.types.ukind(mt) else { unreachable!() };
                let map = self.expr(m);
                let key = self.expr_as(&i[0], k);
                (dst, ok) = (self.dst(v), self.dst(bt));
                self.push(Stmt::MapGet { dst: Some(dst), ok: Some(ok), map, key });
            }
            A::TypeAssert(x, t) => {
                let x = self.expr(x);
                let t = self.type_of(t.as_ref().unwrap());
                (dst, ok) = (self.dst(t), self.dst(bt));
                self.push(Stmt::TypeAssert { dst: Some(dst), ok: Some(ok), x });
            }
            A::Unary(ast::UnOp::Recv, c) => {
                let chan = self.expr(c);
                let t = self.p.types.elem(chan.ty);
                (dst, ok) = (self.dst(t), self.dst(bt));
                self.push(Stmt::Recv { dst: Some(dst), ok: Some(ok), chan });
            }
            k => unreachable!("multi-value {k:?}"),
        }
        vec![self.var(dst), self.var(ok)]
    }
}
