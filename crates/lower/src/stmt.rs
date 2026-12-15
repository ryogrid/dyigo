//! Statements.

use crate::expr::{has_call, not};
use crate::{Jump, Lower, Target, TE};
use dyigo_syntax::ast::{self, BinOp as AB, ExprKind as A, StmtKind as S};
use dyigo_syntax::parser::unparen;
use dyigo_tir::types::INVALID;
use dyigo_tir::*;
use dyigo_types2::E;

/// An assignment target.
#[derive(Clone)]
pub(crate) enum Lhs {
    Blank,
    Place(TE),
    Map(TE, TE),
}

impl Lower<'_> {
    pub(crate) fn stmts(&mut self, v: &'static [ast::Stmt]) {
        for s in v {
            self.stmt(s, None);
        }
    }

    // ---- assignment

    pub(crate) fn lhs(&mut self, e: E) -> Lhs {
        let e = unparen(e);
        if e.is_blank() {
            return Lhs::Blank;
        }
        if let A::Index(x, i) = &e.kind {
            let mt = self.type_of(x);
            if let Kind::Map(k, _) = *self.p.types.ukind(mt) {
                let m = self.expr(x);
                let key = self.expr_as(&i[0], k);
                return Lhs::Map(m, key);
            }
        }
        Lhs::Place(self.expr(e))
    }
    fn lhs_type(&self, l: &Lhs) -> Option<Ty> {
        match l {
            Lhs::Blank => None,
            Lhs::Place(p) => Some(p.ty),
            Lhs::Map(m, _) => Some(self.p.types.elem(m.ty)),
        }
    }
    /// Evaluates the operands of a target, so that later assignments in the
    /// same statement do not change which location it denotes.
    fn stable(&mut self, l: Lhs) -> Lhs {
        match l {
            Lhs::Blank => Lhs::Blank,
            Lhs::Place(p) => Lhs::Place(self.stable_place(p)),
            Lhs::Map(m, k) => Lhs::Map(self.temp(m), self.temp(k)),
        }
    }
    fn stable_place(&mut self, p: TE) -> TE {
        let kind = match p.kind {
            ExprKind::Deref(x) => ExprKind::Deref(Box::new(self.temp(*x))),
            ExprKind::Field(x, i) => ExprKind::Field(Box::new(self.stable_place(*x)), i),
            ExprKind::Index(x, i) => {
                let x = if matches!(self.p.types.ukind(x.ty), Kind::Array(..)) { self.stable_place(*x) } else { self.temp(*x) };
                ExprKind::Index(Box::new(x), Box::new(self.temp(*i)))
            }
            k => k,
        };
        TE::new(p.ty, kind)
    }
    pub(crate) fn assign(&mut self, l: Lhs, v: TE) {
        match l {
            Lhs::Blank => {
                if v.ty != INVALID {
                    self.push(Stmt::Assign(None, v));
                }
            }
            Lhs::Place(p) => {
                let v = self.convert(v, p.ty);
                let mut root = &p;
                while let ExprKind::Field(x, _) | ExprKind::Index(x, _) = &root.kind {
                    if matches!(root.kind, ExprKind::Index(..)) && !matches!(self.p.types.ukind(x.ty), Kind::Array(..)) {
                        break;
                    }
                    root = x;
                }
                if let ExprKind::Var(v) = root.kind {
                    self.reassigned(v);
                }
                self.push(Stmt::Assign(Some(p), v));
            }
            Lhs::Map(map, key) => {
                let t = self.p.types.elem(map.ty);
                let value = self.convert(v, t);
                self.push(Stmt::MapSet { map, key, value });
            }
        }
    }

    /// Evaluates the right side of an assignment with `n` targets. `types`
    /// are the target types where known.
    fn values(&mut self, rhs: &'static [ast::Expr], n: usize, types: &[Option<Ty>]) -> Vec<TE> {
        if rhs.len() != n {
            return self.multi(&rhs[0], n);
        }
        let mut out = vec![];
        for (r, t) in rhs.iter().zip(types) {
            out.push(match t {
                Some(t) => self.expr_as(r, *t),
                None => self.expr(r),
            });
        }
        out
    }

    /// `m[k] = append(m[k], args...)` with one lookup (design/o3/01-map-append.md): the map, the key and the other arguments are evaluated
    /// first, then runtime.mapassign gives the slot, to which the values are appended. Oracle: walkAssign and order.stmt (OAS) in
    /// cmd/compile/internal/walk.
    fn map_append(&mut self, l: E, r: E) -> bool {
        let (ast::ExprKind::Index(x, k), ast::ExprKind::Call { fun, args, spread }) = (&unparen(l).kind, &unparen(r).kind) else { return false };
        let ([k], Some(first)) = (&k[..], args.first()) else { return false };
        let ast::ExprKind::Index(x2, k2) = &unparen(first).kind else { return false };
        if self.builtin_of(fun) != Some(dyigo_types2::BuiltinId::Append) || k2.len() != 1 || !self.same_safe(x, x2) || !self.same_key(k, &k2[0]) {
            return false;
        }
        let mt = self.type_of(x);
        let Kind::Map(kt, vt) = *self.p.types.ukind(mt) else { return false };
        // The extension by make(..., n) keeps its own form.
        if *spread && matches!(&unparen(&args[1]).kind, ast::ExprKind::Call { fun, .. } if self.builtin_of(fun) == Some(dyigo_types2::BuiltinId::Make)) {
            return false;
        }
        let m = self.expr(x);
        let m = self.temp(m);
        let key = self.expr_as(k, kt);
        let key = self.temp(key);
        let et = self.p.types.elem(vt);
        let (mut elems, mut from) = (vec![], None);
        if *spread {
            let f = self.expr(&args[1]);
            let f = self.convert_nil(f, vt);
            from = Some(self.temp(f));
        } else {
            for a in &args[1..] {
                let v = self.expr_as(a, et);
                elems.push(self.temp(v));
            }
        }
        let pt = self.p.types.ptr(vt);
        let dst = self.dst(pt);
        self.push(Stmt::MapSlot { dst, map: m, key });
        let slot = self.var(dst).deref(&self.p.types);
        let dst = self.dst(vt);
        self.push(Stmt::Append { dst, slice: slot.clone(), elems, spread: from, mem: Storage::Heap });
        let v = self.var(dst);
        self.push(Stmt::Assign(Some(slot), v));
        true
    }
    /// The same key in both places: the same variable or field path, or the same constant.
    fn same_key(&self, a: E, b: E) -> bool {
        match (&self.tv(a).val, &self.tv(b).val) {
            (Some(x), Some(y)) => format!("{x:?}") == format!("{y:?}"),
            (None, None) => self.same_safe(a, b),
            _ => false,
        }
    }

    /// `for k := range m { delete(m, k) }` and `for i := range a { a[i] = zero }` become `clear` (design/o2/08-clear-idioms.md).
    /// Oracle: isMapClear and arrayRangeClear in cmd/compile/internal/walk/range.go.
    fn clear_idiom(&mut self, key: Option<E>, value: Option<E>, define: bool, x: E, body: &'static ast::Block) -> bool {
        let (Some(k), None, true, [stmt]) = (key, value, define, &body.stmts[..]) else { return false };
        let Some(ko) = self.new_object(k) else { return false };
        let xt = self.type_of(x);
        let is_key = |l: &Self, e: E| matches!(unparen(e).kind, ast::ExprKind::Ident(_)) && l.object(unparen(e)) == Some(ko);
        match (self.p.types.ukind(xt).clone(), &stmt.kind) {
            (Kind::Map(kt, _), S::Expr(call)) => {
                let ast::ExprKind::Call { fun, args, spread: false } = &unparen(call).kind else { return false };
                if self.builtin_of(fun) != Some(dyigo_types2::BuiltinId::Delete) || args.len() != 2 || !self.same_safe(&args[0], x) || !is_key(self, &args[1]) {
                    return false;
                }
                // A NaN key is never deleted by delete, but by clear.
                if !self.p.types.reflexive(kt) {
                    return false;
                }
                let m = self.expr(x);
                self.push(Stmt::Clear(m));
                true
            }
            (Kind::Slice(et), S::Assign { op: None, lhs, rhs }) | (Kind::Array(_, et), S::Assign { op: None, lhs, rhs }) => {
                let ([l], [r]) = (&lhs[..], &rhs[..]) else { return false };
                let ast::ExprKind::Index(a, i) = &unparen(l).kind else { return false };
                if i.len() != 1 || !is_key(self, &i[0]) || !self.same_safe(a, x) || !self.zero_of(r, et) {
                    return false;
                }
                if let Kind::Array(n, _) = self.p.types.ukind(xt) {
                    // Ranged by value, the loop sees a copy, but stores to the original: all of it becomes zero. Not for
                    // arrays without elements, of which `a[:]` could fault.
                    if *n == 0 {
                        return false;
                    }
                    let place = self.expr(x);
                    let addr = self.addr_of(place);
                    let st = self.p.types.mk(Kind::Slice(et));
                    self.push(Stmt::Clear(TE::new(st, ExprKind::Slice(Box::new(addr), [None, None, None]))));
                    return true;
                }
                let v = self.expr(x);
                self.push(Stmt::Clear(v));
                true
            }
            _ => false,
        }
    }
    /// Do two expressions denote the same, without side effects? Oracle: ir.SameSafeExpr.
    fn same_safe(&self, a: E, b: E) -> bool {
        use ast::ExprKind as K;
        match (&unparen(a).kind, &unparen(b).kind) {
            (K::Ident(_), K::Ident(_)) => self.object(unparen(a)).is_some() && self.object(unparen(a)) == self.object(unparen(b)),
            (K::Selector(x, f), K::Selector(y, g)) => f.name == g.name && self.c.info.selections.contains_key(&unparen(a).id) && self.same_safe(x, y),
            (K::Star(x), K::Star(y)) => self.same_safe(x, y),
            _ => false,
        }
    }
    /// Is the expression a zero value of exactly type `t`? Oracle: ir.IsZero.
    fn zero_of(&mut self, e: E, t: Ty) -> bool {
        if self.is_nil(e) {
            return true;
        }
        if self.type_of(e) != t {
            return false;
        }
        if let Some(v) = self.tv(e).val.clone() {
            return match self.p.types.ukind(t) {
                Kind::Basic(_) => {
                    let c = self.constant(&v, t);
                    match c.kind {
                        ExprKind::Bool(b) => !b,
                        ExprKind::Str(s) => s.is_empty(),
                        ExprKind::Int(i) => i == 0.into(),
                        ExprKind::Float(f) => f == 0.0 && f.is_sign_positive(),
                        ExprKind::Complex(r, i) => r == 0.0 && i == 0.0 && r.is_sign_positive() && i.is_sign_positive(),
                        _ => false,
                    }
                }
                _ => false,
            };
        }
        let ast::ExprKind::CompositeLit { elems, .. } = &unparen(e).kind else { return false };
        match self.p.types.ukind(t).clone() {
            Kind::Struct(fields) => elems.iter().enumerate().all(|(i, el)| {
                let ft = match &el.key {
                    Some(k) => match &k.kind {
                        ast::ExprKind::Ident(n) => fields.iter().find(|f| dyigo_tir::types::unqualified(&f.name) == n).map(|f| f.ty),
                        _ => None,
                    },
                    None => fields.get(i).map(|f| f.ty),
                };
                ft.is_some_and(|ft| self.zero_of(&el.value, ft))
            }),
            Kind::Array(_, et) => elems.iter().all(|el| self.zero_of(&el.value, et)),
            _ => false,
        }
    }

    /// The new variable declared by an identifier on the left of `:=`, if any.
    fn new_object(&self, l: E) -> Option<dyigo_types2::ObjId> {
        self.c.info.defs.get(&l.pos).copied().filter(|o| o.is_some())
    }
    pub(crate) fn declare_obj(&mut self, o: dyigo_types2::ObjId, v: TE) -> VarId {
        let t = self.c.obj_type(o);
        let t = self.to_c(t);
        let v = self.convert(v, t);
        let name = self.c.name(o);
        let var = self.new_var(&name, t);
        self.push(Stmt::Declare(var, v));
        self.vars.insert(o, var);
        var
    }
    /// Sets or defines variables, evaluating targets first if not defining.
    pub(crate) fn set_all(&mut self, define: bool, targets: Vec<(Option<E>, TE)>) {
        let targets: Vec<_> = targets.into_iter().filter_map(|(e, v)| Some((e?, v))).collect();
        if define {
            for (l, v) in targets {
                match self.new_object(l) {
                    _ if l.is_blank() => self.assign(Lhs::Blank, v),
                    Some(o) => {
                        self.declare_obj(o, v);
                    }
                    None => {
                        let l = self.lhs(l);
                        self.assign(l, v);
                    }
                }
            }
            return;
        }
        let places: Vec<_> = targets
            .iter()
            .map(|(l, _)| {
                let l = self.lhs(l);
                self.stable(l)
            })
            .collect();
        for (l, (_, v)) in places.into_iter().zip(targets) {
            self.assign(l, v);
        }
    }

    fn op_assign(&mut self, op: AB, x: E, rhs: impl FnOnce(&mut Self, Ty) -> TE) {
        let l = self.lhs(x);
        let l = self.stable(l);
        let t = self.lhs_type(&l).unwrap();
        match l {
            Lhs::Blank => unreachable!(),
            Lhs::Place(p) => {
                let r = rhs(self, t);
                let v = self.arith(op, p.clone(), r);
                self.assign(Lhs::Place(p), v);
            }
            Lhs::Map(map, key) => {
                let r = rhs(self, t);
                let r = self.temp(r);
                if matches!(op, AB::Div | AB::Rem) {
                    // A division by zero must not add the key.
                    let dst = self.dst(t);
                    self.push(Stmt::MapGet { dst: Some(dst), ok: None, map: map.clone(), key: key.clone() });
                    let old = self.var(dst);
                    let v = self.arith(op, old, r);
                    return self.assign(Lhs::Map(map, key), v);
                }
                let pt = self.p.types.ptr(t);
                let dst = self.dst(pt);
                self.push(Stmt::MapSlot { dst, map, key });
                let slot = self.var(dst).deref(&self.p.types);
                let v = self.arith(op, slot.clone(), r);
                self.push(Stmt::Assign(Some(slot), v));
            }
        }
    }

    // ---- control flow

    /// The value of a condition that is known although it may not be a constant expression.
    /// Oracle: staticBool in cmd/compile/internal/noder/writer.go.
    fn static_bool(&self, e: E) -> Option<bool> {
        let e = unparen(e);
        if let Some(v) = &self.tv(e).val {
            return Some(dyigo_types2::constant::bool_val(v));
        }
        match &e.kind {
            A::Unary(ast::UnOp::Not, x) => Some(!self.static_bool(x)?),
            A::Binary(AB::LAnd, x, y) => match self.static_bool(x) {
                Some(false) => Some(false),
                Some(true) => self.static_bool(y),
                None => None,
            },
            A::Binary(AB::LOr, x, y) => match self.static_bool(x) {
                Some(true) => Some(true),
                Some(false) => self.static_bool(y),
                None => None,
            },
            _ => None,
        }
    }

    pub(crate) fn block(&mut self, f: impl FnOnce(&mut Self)) -> Vec<Stmt> {
        self.begin();
        f(self);
        self.finish()
    }
    /// The body of a loop.
    fn loop_block(&mut self, f: impl FnOnce(&mut Self)) -> Vec<Stmt> {
        self.fx.last_mut().unwrap().depth += 1;
        let b = self.block(f);
        self.fx.last_mut().unwrap().depth -= 1;
        b
    }
    fn depth(&self) -> usize {
        self.fx.len() - 1
    }
    /// Runs `f` with a new innermost branch target.
    pub(crate) fn with_target(&mut self, label: Option<&str>, brk: LabelId, cont: Option<LabelId>, f: impl FnOnce(&mut Self)) {
        let d = self.depth();
        let t = Target { label: label.map(Into::into), brk: (Jump::Break(brk), d), cont: cont.map(|c| (Jump::Continue(c), d)) };
        self.fx.last_mut().unwrap().targets.push(t);
        f(self);
        self.fx.last_mut().unwrap().targets.pop();
    }
    /// Finds a branch target, looking out of range-over-func bodies.
    fn target(&self, label: Option<&str>, cont: bool) -> (Jump, usize) {
        for f in self.fx.iter().rev() {
            for t in f.targets.iter().rev() {
                if (label.is_none() && (!cont || t.cont.is_some())) || (label.is_some() && t.label.as_deref() == label) {
                    return if cont { t.cont.unwrap() } else { t.brk };
                }
            }
            if f.range.is_none() {
                break;
            }
        }
        unreachable!("branch without target")
    }

    /// Declares the labels of a function body, for forward jumps.
    pub(crate) fn collect_labels(&mut self, v: &'static [ast::Stmt]) {
        for s in v {
            match &s.kind {
                S::Labeled(l, s) => {
                    let id = self.new_label();
                    self.fx.last_mut().unwrap().labels.insert(l.name.clone(), id);
                    self.collect_labels(std::slice::from_ref(&**s));
                }
                S::Block(b) => self.collect_labels(&b.stmts),
                S::If { then, els, .. } => {
                    self.collect_labels(&then.stmts);
                    if let Some(e) = els {
                        self.collect_labels(std::slice::from_ref(&**e));
                    }
                }
                S::Switch { cases, .. } | S::TypeSwitch { cases, .. } => cases.iter().for_each(|c| self.collect_labels(&c.body)),
                S::Select(cases) => cases.iter().for_each(|c| self.collect_labels(&c.body)),
                S::For { body, .. } => self.collect_labels(&body.stmts),
                // Bodies that become functions declare their own.
                S::Range { body, x, .. } if !self.ranges_over_func(x) => self.collect_labels(&body.stmts),
                _ => {}
            }
        }
    }
    fn ranges_over_func(&mut self, x: E) -> bool {
        let t = self.type_of(x);
        matches!(self.p.types.ukind(t), Kind::Func(_))
    }

    fn init(&mut self, s: &'static Option<Box<ast::Stmt>>) {
        if let Some(s) = s {
            self.stmt(s, None);
        }
    }

    pub(crate) fn stmt(&mut self, s: &'static ast::Stmt, label: Option<&str>) {
        let outer = std::mem::replace(&mut self.at, s.pos);
        self.stmt_at(s, label);
        self.at = outer;
    }
    fn stmt_at(&mut self, s: &'static ast::Stmt, label: Option<&str>) {
        match &s.kind {
            S::Empty => {}
            S::Expr(e) => {
                let e = unparen(e);
                match &e.kind {
                    A::Call { .. } => {
                        self.call(e);
                    }
                    _ => {
                        self.expr(e);
                    }
                }
            }
            S::Send(c, v) => {
                let c = self.expr(c);
                let t = self.p.types.elem(c.ty);
                let v = self.expr_as(v, t);
                self.push(Stmt::Send(c, v));
            }
            S::IncDec(x, inc) => {
                let one = dyigo_types2::Const::int(1);
                self.op_assign(if *inc { AB::Add } else { AB::Sub }, x, |l, t| l.constant(&one, t));
            }
            S::Assign { op: Some(op), lhs, rhs } => {
                self.op_assign(*op, &lhs[0], |l, t| if op.is_shift() { l.shift_count(&rhs[0]) } else { l.expr_as(&rhs[0], t) });
            }
            S::Assign { op: None, lhs, rhs } => {
                if let ([l], [r]) = (&lhs[..], &rhs[..]) {
                    if self.map_append(l, r) {
                        return;
                    }
                    let l = self.lhs(l);
                    let v = match self.lhs_type(&l) {
                        Some(t) => self.expr_as(r, t),
                        None => self.expr(r),
                    };
                    return self.assign(l, v);
                }
                let places: Vec<_> = lhs
                    .iter()
                    .map(|l| {
                        let l = self.lhs(l);
                        self.stable(l)
                    })
                    .collect();
                let types: Vec<_> = places.iter().map(|l| self.lhs_type(l)).collect();
                let vals = self.values(rhs, lhs.len(), &types);
                let vals: Vec<_> = vals.into_iter().map(|v| if v.ty == INVALID { v } else { self.temp(v) }).collect();
                for (l, v) in places.into_iter().zip(vals) {
                    self.assign(l, v);
                }
            }
            S::Define { lhs, rhs } => {
                let mut types = vec![];
                for l in lhs {
                    let o = self.new_object(l).or_else(|| self.c.info.uses.get(&l.pos).copied());
                    types.push(o.filter(|_| !l.is_blank()).map(|o| {
                        let t = self.c.obj_type(o);
                        self.to_c(t)
                    }));
                }
                let mut vals = self.values(rhs, lhs.len(), &types);
                if vals.len() > 1 {
                    vals = vals.into_iter().map(|v| self.temp(v)).collect();
                }
                self.set_all(true, lhs.iter().map(Some).zip(vals).collect());
            }
            S::Go(e) => {
                let (c, _) = self.thunk(e, false);
                self.push(Stmt::Go(c));
            }
            S::Defer(e) => {
                let (closure, direct) = self.thunk(e, true);
                let frame = self.frame();
                self.var(frame);
                self.push(Stmt::Defer { frame, closure, direct, mem: Storage::Heap });
            }
            S::Return(v) => self.ret(v),
            S::Break(l) => {
                let (j, d) = self.target(l.as_ref().map(|l| &*l.name), false);
                self.jump(j, d);
            }
            S::Continue(l) => {
                let (j, d) = self.target(l.as_ref().map(|l| &*l.name), true);
                self.jump(j, d);
            }
            S::Goto(l) => {
                let d = (0..self.fx.len()).rev().find(|d| self.fx[*d].labels.contains_key(&l.name)).expect("label is declared");
                let id = self.fx[d].labels[&l.name];
                self.jump(Jump::Goto(id), d);
            }
            S::Fallthrough => {} // handled by `switch`
            S::Block(b) => self.stmts(&b.stmts),
            S::If { init, cond, then, els } => {
                self.init(init);
                // Code that never runs does not count, neither for the linker nor for the escape
                // analysis. Oracle: ifStmt in cmd/compile/internal/noder/writer.go.
                match self.static_bool(cond) {
                    Some(true) => return self.stmts(&then.stmts),
                    Some(false) => {
                        if let Some(e) = els {
                            self.stmt(e, None);
                        }
                        return;
                    }
                    None => {}
                }
                let c = self.expr_as(cond, Basic::Bool.ty());
                let a = self.block(|l| l.stmts(&then.stmts));
                let b = self.block(|l| {
                    if let Some(e) = els {
                        l.stmt(e, None);
                    }
                });
                self.push(Stmt::If(c, a, b));
            }
            S::Switch { init, tag, cases } => {
                self.init(init);
                self.switch(tag.as_ref(), cases, label);
            }
            S::TypeSwitch { init, bind, x, cases } => {
                self.init(init);
                self.type_switch(bind.is_some(), x, cases, label);
            }
            S::Select(cases) => self.select(cases, label),
            S::For { init, cond, post, body } => {
                self.init(init);
                let mut vars = vec![];
                if let (Some(S::Define { lhs, .. }), false) = (init.as_ref().map(|s| &s.kind), self.fx.last().unwrap().old_loops) {
                    vars = lhs.iter().filter(|l| !l.is_blank()).filter_map(|l| self.new_object(l)).filter_map(|o| self.vars.get(&o).copied()).collect();
                }
                let id = self.new_label();
                self.fx.last_mut().unwrap().depth += 1;
                let depth = self.fx.last().unwrap().depth;
                vars.iter().for_each(|v| self.var_depths[*v as usize] = depth);
                let body = self.block(|l| {
                    if let Some(c) = cond {
                        let c = l.expr_as(c, Basic::Bool.ty());
                        l.push(Stmt::If(not(c), vec![Stmt::Break(id)], vec![]));
                    }
                    l.with_target(label, id, Some(id), |l| l.stmts(&body.stmts));
                });
                let before: Vec<_> = vars.iter().map(|v| (*v, self.p.vars[*v as usize].changed)).collect();
                let funcs = self.p.funcs.len();
                let post = self.block(|l| {
                    // Each iteration has its own copy of the variables.
                    for v in vars {
                        let e = l.var(v);
                        l.push(Stmt::Declare(v, e));
                    }
                    if let Some(p) = post {
                        l.stmt(p, None);
                    }
                });
                if self.p.funcs.len() == funcs {
                    // What changes is the new copy, which no closure knows yet.
                    before.into_iter().for_each(|(v, c)| self.p.vars[v as usize].changed = c);
                }
                self.fx.last_mut().unwrap().depth -= 1;
                self.push(Stmt::Loop { label: id, body, post });
            }
            S::Range { key, value, define, x, body, .. } => self.range(key.as_ref(), value.as_ref(), *define, x, body, label),
            S::Labeled(l, st) => {
                if l.name != "_" {
                    let id = self.fx.last().unwrap().labels[&l.name];
                    self.push(Stmt::Label(id));
                }
                self.stmt(st, Some(&l.name));
            }
            S::Decl(decls) => {
                for d in decls {
                    if let ast::Decl::Var(v) = d {
                        self.var_decl(v);
                    }
                }
            }
        }
    }

    fn var_decl(&mut self, v: &'static ast::ValueSpec) {
        let objs: Vec<_> = v.names.iter().map(|n| self.c.info.defs[&n.pos]).collect();
        let mut types = vec![];
        for o in &objs {
            let t = self.c.obj_type(*o);
            types.push(Some(self.to_c(t)));
        }
        let mut vals = if v.values.is_empty() {
            types.iter().map(|t| TE::zero(t.unwrap())).collect()
        } else {
            self.values(&v.values, objs.len(), &types)
        };
        if vals.len() > 1 {
            vals = vals.into_iter().map(|v| self.temp(v)).collect();
        }
        for (o, v) in objs.into_iter().zip(vals) {
            self.declare_obj(o, v);
        }
    }

    fn ret(&mut self, v: &'static [ast::Expr]) {
        let real = self.fx.last().unwrap().real;
        let results = self.p.funcs[self.fx[real].id as usize].results.clone();
        let types: Vec<_> = results.iter().map(|r| Some(self.p.vars[*r as usize].ty)).collect();
        if !v.is_empty() {
            let mut vals = self.values(v, results.len(), &types);
            if vals.len() > 1 {
                // Results may be operands: return b, a
                vals = vals.into_iter().map(|v| if v.ty == INVALID { v } else { self.temp(v) }).collect();
            }
            for (r, v) in results.into_iter().zip(vals) {
                let t = self.p.vars[r as usize].ty;
                let v = self.convert(v, t);
                self.set_var(r, v);
            }
        }
        self.jump(Jump::Return, real);
    }

    /// Lowers clauses given as (condition builder, body) to a chain of tests
    /// followed by the bodies.
    fn clauses(
        &mut self, label: Option<&str>, n: usize, default: Option<usize>, tests: impl FnOnce(&mut Self, &[LabelId]),
        mut body: impl FnMut(&mut Self, usize) -> bool,
    ) {
        let end = self.new_label();
        let labels: Vec<_> = (0..n).map(|_| self.new_label()).collect();
        let stmts = self.block(|l| {
            tests(l, &labels);
            l.push(match default {
                Some(i) => Stmt::Goto(labels[i]),
                None => Stmt::Break(end),
            });
            l.with_target(label, end, None, |l| {
                for (i, b) in labels.iter().enumerate() {
                    l.push(Stmt::Label(*b));
                    let falls = body(l, i);
                    l.push(if falls { Stmt::Goto(labels[i + 1]) } else { Stmt::Break(end) });
                }
            });
        });
        self.push(Stmt::Block { label: end, body: stmts });
    }

    fn switch(&mut self, tag: Option<E>, cases: &'static [ast::CaseClause], label: Option<&str>) {
        let constant = cases.iter().flat_map(|c| c.exprs.iter().flatten()).all(|e| self.tv(e).val.is_some());
        let tag = tag.map(|t| {
            let mut v = self.expr(t);
            if let (ExprKind::Convert(x), true) = (&v.kind, constant) {
                let bytes = matches!(self.p.types.ukind(x.ty), Kind::Slice(e) if self.p.types.basic(*e) == Some(Basic::Uint8));
                if bytes && self.p.types.is_string(v.ty) {
                    v.mem = Storage::Shared; // only compared with the cases, before anything else happens
                }
            }
            self.temp(v)
        });
        let default = cases.iter().position(|c| c.exprs.is_none());
        self.clauses(
            label,
            cases.len(),
            default,
            |l, labels| {
                for (c, b) in cases.iter().zip(labels) {
                    for e in c.exprs.iter().flatten() {
                        let hit = match &tag {
                            Some(t) => {
                                let v = l.expr(e);
                                l.compare(CmpOp::Eq, t.clone(), v)
                            }
                            None => {
                                let v = l.expr(e);
                                if l.p.types.is_interface(v.ty) {
                                    l.compare(CmpOp::Eq, v, TE::bool(true))
                                } else {
                                    v
                                }
                            }
                        };
                        l.push(Stmt::If(hit, vec![Stmt::Goto(*b)], vec![]));
                    }
                }
            },
            |l, i| {
                l.stmts(&cases[i].body);
                matches!(cases[i].body.last(), Some(ast::Stmt { kind: S::Fallthrough, .. }))
            },
        );
    }

    fn type_switch(&mut self, bind: bool, x: E, cases: &'static [ast::CaseClause], label: Option<&str>) {
        let v = self.expr(x);
        let v = self.temp(v);
        let default = cases.iter().position(|c| c.exprs.is_none());
        let (x1, x2) = (v.clone(), v);
        self.clauses(
            label,
            cases.len(),
            default,
            |l, labels| {
                for (c, b) in cases.iter().zip(labels) {
                    for e in c.exprs.iter().flatten() {
                        let x = Box::new(x1.clone());
                        let kind = if l.is_nil(e) {
                            ExprKind::IsNil(x)
                        } else {
                            let t = l.type_of(e);
                            ExprKind::TypeIs(x, t)
                        };
                        l.push(Stmt::If(TE::new(Basic::Bool.ty(), kind), vec![Stmt::Goto(*b)], vec![]));
                    }
                }
            },
            |l, i| {
                let c = &cases[i];
                if bind {
                    let o = l.c.info.implicits.get(&c.pos).copied().expect("type switch variable");
                    let v = match c.exprs.as_deref() {
                        Some([e]) if !l.is_nil(e) => {
                            let t = l.type_of(e);
                            TE::new(t, ExprKind::Unpack(Box::new(x2.clone())))
                        }
                        _ => x2.clone(),
                    };
                    l.declare_obj(o, v);
                }
                l.stmts(&c.body);
                false
            },
        );
    }

    fn select(&mut self, cases: &'static [ast::CommClause], label: Option<&str>) {
        let mut out = vec![];
        for c in cases {
            let Some(comm) = &c.comm else { continue };
            let case = match &comm.kind {
                S::Send(c, v) => {
                    let chan = self.expr(c);
                    let chan = self.temp(chan);
                    let t = self.p.types.elem(chan.ty);
                    let v = self.expr_as(v, t);
                    SelectCase { chan, send: Some(self.temp(v)), dst: None }
                }
                other => {
                    let r = match other {
                        S::Expr(r) => r,
                        S::Assign { rhs, .. } | S::Define { rhs, .. } => &rhs[0],
                        _ => unreachable!(),
                    };
                    let A::Unary(_, c) = &unparen(r).kind else { unreachable!() };
                    let chan = self.expr(c);
                    let chan = self.temp(chan);
                    let t = self.p.types.elem(chan.ty);
                    SelectCase { chan, send: None, dst: Some(self.dst(t)) }
                }
            };
            out.push(case);
        }
        let dsts: Vec<_> = out.iter().map(|c| c.dst).collect();
        let (chosen, ok) = (self.dst(Basic::Int.ty()), self.dst(Basic::Bool.ty()));
        let default = cases.iter().position(|c| c.comm.is_none());
        if let ([_], Some(c)) = (&out[..], cases.iter().find_map(|c| c.comm.as_ref())) {
            self.at = c.pos; // gc makes it a plain operation
        }
        self.push(Stmt::Select { cases: out, default: default.is_some(), chosen, ok });
        // Index of each clause among the communications.
        let mut n = 0;
        let index: Vec<_> = cases
            .iter()
            .map(|c| {
                n += c.comm.is_some() as usize;
                n.wrapping_sub(1)
            })
            .collect();
        let int = Basic::Int.ty();
        self.clauses(
            label,
            cases.len(),
            default,
            |l, labels| {
                for (i, b) in labels.iter().enumerate() {
                    if cases[i].comm.is_some() {
                        let c = l.var(chosen);
                        let hit = l.compare(CmpOp::Eq, c, TE::int(int, index[i] as i64));
                        l.push(Stmt::If(hit, vec![Stmt::Goto(*b)], vec![]));
                    }
                }
            },
            |l, i| {
                if let Some(S::Assign { lhs, .. } | S::Define { lhs, .. }) = cases[i].comm.as_ref().map(|c| &c.kind) {
                    let define = matches!(cases[i].comm.as_ref().unwrap().kind, S::Define { .. });
                    let mut targets = vec![(Some(&lhs[0]), l.var(dsts[index[i]].unwrap()))];
                    if let Some(x) = lhs.get(1) {
                        targets.push((Some(x), l.var(ok)));
                    }
                    l.set_all(define, targets);
                }
                l.stmts(&cases[i].body);
                false
            },
        );
    }

    // ---- range

    fn range(&mut self, key: Option<E>, value: Option<E>, define: bool, x: E, body: &'static ast::Block, label: Option<&str>) {
        if self.clear_idiom(key, value, define, x, body) {
            return;
        }
        let xt = self.type_of(x);
        if matches!(self.p.types.ukind(xt), Kind::Func(_)) {
            return self.range_func(key, value, define, x, body, label);
        }
        let int = Basic::Int.ty();
        let bool = Basic::Bool.ty();
        let blank = |e: &E| e.is_blank();
        let value = value.filter(|v| !blank(v) || !define);
        let used = value.filter(|v| !blank(v)).is_some();
        let key = key.filter(|k| !blank(k));
        // Before Go 1.22 the variables are shared by all iterations.
        let old = define && self.fx.last().unwrap().old_loops;
        if old {
            for e in [key, value].into_iter().flatten().filter(|e| !blank(e)) {
                if let Some(o) = self.new_object(e) {
                    let t = self.c.obj_type(o);
                    let t = self.to_c(t);
                    self.declare_obj(o, TE::zero(t));
                }
            }
        }
        let set = |l: &mut Self, k: Option<TE>, v: Option<TE>| {
            let mut t = vec![];
            for (e, x) in [(key, k), (value, v)] {
                if let (Some(e), Some(x)) = (e, x) {
                    t.push((Some(e), x));
                }
            }
            if old {
                for (e, x) in t {
                    if let Some(o) = l.new_object(e.unwrap()) {
                        let v = l.vars[&o];
                        l.set_var(v, x);
                    }
                }
            } else {
                l.set_all(define, t);
            }
        };
        let id = self.new_label();
        let body_of = |l: &mut Self| l.with_target(label, id, Some(id), |l| l.stmts(&body.stmts));
        let stop = |l: &mut Self, go_on: TE| l.push(Stmt::If(not(go_on), vec![Stmt::Break(id)], vec![]));
        let k = self.p.types.ukind(xt).clone();
        match k {
            Kind::Map(kt, vt) => {
                let m = self.expr(x);
                let it = self.dst(types::MAP_ITER);
                self.push(Stmt::MapIterInit { it, map: m });
                let stmts = self.loop_block(|l| {
                    let more = l.dst(bool);
                    let k = key.map(|_| l.dst(kt));
                    let v = value.filter(|_| used).map(|_| l.dst(vt));
                    l.push(Stmt::MapIterNext { it, more, key: k, value: v });
                    let c = l.var(more);
                    stop(l, c);
                    let (k, v) = (k.map(|k| l.var(k)), v.map(|v| l.var(v)));
                    set(l, k, v);
                    body_of(l);
                });
                self.push(Stmt::Loop { label: id, body: stmts, post: vec![] });
            }
            Kind::Chan(_, t) => {
                let c = self.expr(x);
                let chan = self.temp(c);
                let stmts = self.loop_block(|l| {
                    let (dst, ok) = (l.dst(t), l.dst(bool));
                    l.push(Stmt::Recv { dst: Some(dst), ok: Some(ok), chan });
                    let c = l.var(ok);
                    stop(l, c);
                    let v = l.var(dst);
                    set(l, Some(v), None);
                    body_of(l);
                });
                self.push(Stmt::Loop { label: id, body: stmts, post: vec![] });
            }
            Kind::Basic(Basic::String) => {
                let s = self.expr(x);
                let s = self.temp(s);
                let next = self.new_var(".pos", int);
                self.push(Stmt::Declare(next, TE::zero(int)));
                let stmts = self.loop_block(|l| {
                    let n = l.var(next);
                    let pos = l.temp(n);
                    let len = TE::new(int, ExprKind::Len(Box::new(s.clone())));
                    let c = l.compare(CmpOp::Lt, pos.clone(), len);
                    stop(l, c);
                    let (rune, width) = (l.dst(Basic::Int32.ty()), l.dst(int));
                    l.push(Stmt::DecodeRune { s, pos: pos.clone(), rune, width });
                    let w = l.var(width);
                    let n = l.arith(AB::Add, pos.clone(), w);
                    l.set_var(next, n);
                    let r = l.var(rune);
                    set(l, Some(pos), Some(r));
                    body_of(l);
                });
                self.push(Stmt::Loop { label: id, body: stmts, post: vec![] });
            }
            k => {
                // Counted loops: integers, slices, arrays, pointers to arrays.
                let array = match &k {
                    Kind::Array(n, _) => Some(*n),
                    Kind::Pointer(a) => match self.p.types.ukind(*a) {
                        Kind::Array(n, _) => Some(*n),
                        _ => unreachable!(),
                    },
                    _ => None,
                };
                let (mut base, mut kt) = (None, int);
                let n = match array {
                    Some(n) => {
                        // Not evaluated if only the (constant) length matters.
                        if used {
                            let v = self.expr(x);
                            base = Some(self.temp(v));
                        } else if has_call(x) {
                            let v = self.expr(x);
                            self.push(Stmt::Assign(None, v));
                        }
                        TE::int(int, n)
                    }
                    None if matches!(k, Kind::Slice(_)) => {
                        let v = self.expr(x);
                        let v = self.temp(v);
                        base = Some(v.clone());
                        self.temp(TE::new(int, ExprKind::Len(Box::new(v))))
                    }
                    None => {
                        kt = match key {
                            // `for i = range 10` takes the type of i.
                            Some(k) if self.tv(x).val.is_some() && !define => self.type_of(k),
                            _ => xt,
                        };
                        let v = self.expr_as(x, kt);
                        self.temp(v)
                    }
                };
                let i = self.new_var(".i", kt);
                self.push(Stmt::Declare(i, TE::int(kt, 0)));
                let stmts = self.loop_block(|l| {
                    let iv = l.var(i);
                    let c = l.compare(CmpOp::Lt, iv.clone(), n);
                    stop(l, c);
                    let v = base.filter(|_| used).map(|b| l.index(b, iv.clone()));
                    set(l, Some(iv), v);
                    body_of(l);
                });
                let post = self.block(|l| {
                    let iv = l.var(i);
                    let n = l.arith(AB::Add, iv, TE::int(kt, 1));
                    l.set_var(i, n);
                });
                self.push(Stmt::Loop { label: id, body: stmts, post });
            }
        }
    }
}
