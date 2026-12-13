//! Statements.

use crate::{Gen, Target, VarLoc};
use dyigo_syntax::{ast::*, parser::unparen};
use dyigo_types::*;

/// Where an assignment goes.
enum Place {
    Blank,
    Var(VarLoc, Ty),
    Addr(String, Ty),
    Map { t: Ty, m: String, key: String },
}

/// Could evaluating the operands of this assignment target run user code?
fn has_call(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Call { .. } | ExprKind::Unary(UnOp::Recv, _) | ExprKind::CompositeLit { .. } => true,
        ExprKind::Paren(x) | ExprKind::Star(x) | ExprKind::Selector(x, _) | ExprKind::Unary(_, x)
        | ExprKind::TypeAssert(x, _) => has_call(x),
        ExprKind::Index(x, i) => has_call(x) || i.iter().any(has_call),
        ExprKind::Binary(_, x, y) => has_call(x) || has_call(y),
        ExprKind::Slice(x, p) => has_call(x) || p.iter().flatten().any(|p| has_call(p)),
        _ => false,
    }
}

impl Gen {
    pub(crate) fn stmts(&mut self, v: &[Stmt]) {
        for s in v {
            self.stmt(s, None);
        }
    }

    fn place(&mut self, e: &Expr) -> Place {
        let e = unparen(e);
        if matches!(&e.kind, ExprKind::Ident(n) if n == "_") {
            return Place::Blank;
        }
        let t = self.info.tv[&e.id].ty;
        if let Some(l) = self.simple_var(e) {
            return Place::Var(l, t);
        }
        if let ExprKind::Index(x, i) = &e.kind {
            let mt = self.info.tv[&x.id].ty;
            if let Kind::Map(k, _) = *self.info.types.ukind(mt) {
                let m = self.expr(x);
                let v = self.expr_as(&i[0], k);
                return Place::Map { t: mt, m, key: self.spill(k, &v) };
            }
        }
        Place::Addr(self.addr(e), t)
    }
    fn assign(&mut self, p: Place, v: &str, from: Ty) {
        match p {
            Place::Blank => {}
            Place::Var(l, t) => {
                let v = self.convert(v, from, t);
                self.store_loc(&l, t, &v);
            }
            Place::Addr(a, t) => {
                let v = self.convert(v, from, t);
                self.store(t, &v, &a);
            }
            Place::Map { t, m, key } => {
                let el = self.elem(t);
                let v = self.convert(v, from, el);
                let rt = self.rtype(t);
                let a = self.val(&format!("call ptr @rt_mapassign(ptr {rt}, ptr {m}, ptr {key})"));
                self.store(el, &v, &a);
            }
        }
    }

    /// Declares the variable defined at `e`, or assigns if `:=` reuses one.
    fn define_one(&mut self, e: &Expr, v: &str, from: Ty) {
        if let Some(o) = self.info.uses.get(&e.id).copied() {
            let t = self.info.objs[o as usize].ty;
            let l = self.var_loc(o);
            self.assign(Place::Var(l, t), v, from);
        } else if let Some(o) = self.info.defs.get(&e.pos).copied() {
            let t = self.info.objs[o as usize].ty;
            let v = self.convert(v, from, t);
            self.declare(o, &v, t);
        }
    }

    fn label_block(&mut self, name: &str) -> String {
        if let Some(l) = self.f.labels.get(name) {
            return l.clone();
        }
        let l = self.new_label("label");
        self.f.labels.insert(name.into(), l.clone());
        l
    }

    fn init(&mut self, s: &Option<Box<Stmt>>) {
        if let Some(s) = s {
            self.stmt(s, None);
        }
    }

    fn with_target(&mut self, label: Option<&str>, brk: &str, cont: Option<&str>, f: impl FnOnce(&mut Gen)) {
        self.f.targets.push(Target { label: label.map(Into::into), brk: brk.into(), cont: cont.map(Into::into) });
        f(self);
        self.f.targets.pop();
    }

    fn values(&mut self, rhs: &[Expr], want: usize) -> Vec<(String, Ty)> {
        if rhs.len() == want {
            rhs.iter().map(|r| self.expr_tv(r)).collect()
        } else {
            self.multi(&rhs[0], want)
        }
    }

    fn stmt(&mut self, s: &Stmt, label: Option<&str>) {
        match &s.kind {
            StmtKind::Empty => {}
            StmtKind::Expr(e) => {
                let e = unparen(e);
                if let ExprKind::Call { .. } = &e.kind {
                    self.call(e);
                } else {
                    self.expr(e);
                }
            }
            StmtKind::Send(c, v) => {
                let t = self.elem(self.info.tv[&c.id].ty);
                let c = self.expr(c);
                let v = self.expr_as(v, t);
                let p = self.spill(t, &v);
                self.emit(&format!("call void @rt_send(ptr {c}, ptr {p})"));
            }
            StmtKind::IncDec(x, inc) => {
                let t = self.info.tv[&x.id].ty;
                let one = if self.info.types.is_float(t) { "0x3FF0000000000000" } else { "1" };
                self.op_assign(if *inc { BinOp::Add } else { BinOp::Sub }, x, |_| (one.into(), t));
            }
            StmtKind::Assign { op: Some(op), lhs, rhs } => self.op_assign(*op, &lhs[0], |g| g.expr_tv(&rhs[0])),
            StmtKind::Assign { op: None, lhs, rhs } => {
                if lhs.len() == 1 && !has_call(&lhs[0]) {
                    // The target's operands are evaluated after calls on the right.
                    let (v, t) = self.expr_tv(&rhs[0]);
                    let p = self.place(&lhs[0]);
                    self.assign(p, &v, t);
                    return;
                }
                let places: Vec<_> = lhs.iter().map(|l| self.place(l)).collect();
                let vals = self.values(rhs, lhs.len());
                for (p, (v, t)) in places.into_iter().zip(vals) {
                    self.assign(p, &v, t);
                }
            }
            StmtKind::Define { lhs, rhs } => {
                let vals = self.values(rhs, lhs.len());
                for (l, (v, t)) in lhs.iter().zip(vals) {
                    self.define_one(l, &v, t);
                }
            }
            StmtKind::Go(e) => {
                let (c, _) = self.thunk(e, false);
                self.emit(&format!("call void @rt_go(ptr {c})"));
            }
            StmtKind::Defer(e) => {
                let (c, direct) = self.thunk(e, true);
                let frame = self.f.frame.clone().unwrap();
                self.emit(&format!("call void @rt_defer(ptr {frame}, ptr {c}, i8 zeroext {})", direct as u8));
            }
            StmtKind::Return(v) => self.ret_stmt(v),
            StmtKind::Break(l) => {
                let l = l.as_ref().map(|l| &l.name);
                let t = self.f.targets.iter().rev().find(|t| l.is_none() || t.label.as_ref() == l);
                let t = t.unwrap().brk.clone();
                self.br(&t);
            }
            StmtKind::Continue(l) => {
                let l = l.as_ref().map(|l| &l.name);
                let t = self.f.targets.iter().rev().find(|t| t.cont.is_some() && (l.is_none() || t.label.as_ref() == l));
                let t = t.unwrap().cont.clone().unwrap();
                self.br(&t);
            }
            StmtKind::Goto(l) => {
                let b = self.label_block(&l.name);
                self.br(&b);
            }
            StmtKind::Fallthrough => {
                let l = self.f.fallthrough.clone().unwrap();
                self.br(&l);
            }
            StmtKind::Block(b) => self.stmts(&b.stmts),
            StmtKind::If { init, cond, then, els } => {
                self.init(init);
                let c = self.cond(cond);
                let (a, b, d) = (self.new_label("then"), self.new_label("else"), self.new_label("endif"));
                self.cond_br(&c, &a, if els.is_some() { &b } else { &d });
                self.label(&a);
                self.stmts(&then.stmts);
                if !self.f.terminated {
                    self.br(&d);
                }
                if let Some(e) = els {
                    self.label(&b);
                    self.stmt(e, None);
                }
                self.label(&d);
            }
            StmtKind::Switch { init, tag, cases } => {
                self.init(init);
                self.switch(tag.as_ref(), cases, label);
            }
            StmtKind::TypeSwitch { init, bind, x, cases } => {
                self.init(init);
                self.type_switch(bind.is_some(), x, cases, label);
            }
            StmtKind::Select(cases) => self.select(cases, label),
            StmtKind::For { init, cond, post, body } => {
                self.init(init);
                let (top, b) = (self.new_label("for"), self.new_label("body"));
                let (next, end) = (self.new_label("post"), self.new_label("endfor"));
                self.label(&top);
                if let Some(c) = cond {
                    let c = self.cond(c);
                    self.cond_br(&c, &b, &end);
                }
                self.label(&b);
                self.with_target(label, &end, Some(&next), |g| g.stmts(&body.stmts));
                self.label(&next);
                // Each iteration has its own copy of the variables (Go 1.22).
                if let Some(StmtKind::Define { lhs, .. }) = init.as_ref().map(|s| &s.kind) {
                    for l in lhs {
                        let Some(o) = self.info.defs.get(&l.pos).copied() else { continue };
                        if let Some(loc @ VarLoc::Boxed(_)) = self.f.vars.get(&o).cloned() {
                            let t = self.info.objs[o as usize].ty;
                            let v = self.load_loc(&loc, t);
                            self.declare(o, &v, t);
                        }
                    }
                }
                self.init(post);
                self.br(&top);
                self.label(&end);
            }
            StmtKind::Range { key, value, define, x, body } => {
                self.range(key.as_ref(), value.as_ref(), *define, x, body, label)
            }
            StmtKind::Labeled(l, st) => {
                let b = self.label_block(&l.name);
                self.label(&b);
                self.stmt(st, Some(&l.name));
            }
            StmtKind::Decl(decls) => {
                for d in decls {
                    let Decl::Var(v) = d else { continue };
                    let ids: Vec<_> = v.names.iter().map(|n| self.info.defs[&n.pos]).collect();
                    let vals: Vec<_> = if v.values.is_empty() {
                        let t = self.info.objs[ids[0] as usize].ty;
                        ids.iter().map(|_| (self.zero(t), t)).collect()
                    } else {
                        self.values(&v.values, ids.len())
                    };
                    for (o, (x, from)) in ids.into_iter().zip(vals) {
                        let t = self.info.objs[o as usize].ty;
                        let x = self.convert(&x, from, t);
                        self.declare(o, &x, t);
                    }
                }
            }
        }
    }

    /// `x op= y`, evaluating the operands of `x` once.
    fn op_assign(&mut self, op: BinOp, x: &Expr, rhs: impl FnOnce(&mut Gen) -> (String, Ty)) {
        let t = self.info.tv[&x.id].ty;
        let p = self.place(x);
        let (v, vt) = rhs(self);
        let old = match &p {
            Place::Blank => unreachable!(),
            Place::Var(l, t) => self.load_loc(l, *t),
            Place::Addr(a, t) => self.load(*t, a),
            Place::Map { t: mt, m, key } => {
                // The entry is created only after the operation has succeeded.
                let rt = self.rtype(*mt);
                let e = self.val(&format!("call ptr @rt_mapget(ptr {rt}, ptr {m}, ptr {key})"));
                let c = self.val(&format!("icmp eq ptr {e}, null"));
                let z = self.alloca(t);
                let zero = self.zero(t);
                self.store(t, &zero, &z);
                let e = self.val(&format!("select i1 {c}, ptr {z}, ptr {e}"));
                self.load(t, &e)
            }
        };
        let r = self.arith(op, &old, t, &v, vt);
        self.assign(p, &r, t);
    }

    fn ret_stmt(&mut self, v: &[Expr]) {
        let tys = self.f.results.clone();
        let has_slots = !self.f.result_locs.is_empty();
        if !v.is_empty() {
            let vals = self.values(v, tys.len());
            let vals: Vec<_> = vals.into_iter().zip(&tys).map(|((v, f), t)| self.convert(&v, f, *t)).collect();
            if !has_slots {
                return self.ret(&vals);
            }
            for ((l, v), t) in self.f.result_locs.clone().iter().zip(&vals).zip(&tys) {
                self.store_loc(l, *t, v);
            }
        }
        if self.f.frame.is_some() {
            self.br("deferreturn");
        } else if has_slots {
            self.ret_slots();
        } else {
            self.term("ret void");
        }
    }

    fn switch(&mut self, tag: Option<&Expr>, cases: &[CaseClause], label: Option<&str>) {
        let tag = tag.map(|t| self.expr_tv(t));
        let end = self.new_label("endswitch");
        let bodies: Vec<_> = cases.iter().map(|_| self.new_label("case")).collect();
        let mut default = end.clone();
        for (c, b) in cases.iter().zip(&bodies) {
            let Some(list) = &c.exprs else {
                default = b.clone();
                continue;
            };
            for e in list {
                let hit = match &tag {
                    Some((v, t)) => {
                        let (x, xt) = self.expr_tv(e);
                        self.compare(BinOp::Eq, v, *t, &x, xt)
                    }
                    None => self.cond(e),
                };
                let next = self.new_label("next");
                self.cond_br(&hit, b, &next);
                self.label(&next);
            }
        }
        self.br(&default);
        let saved = self.f.fallthrough.take();
        self.with_target(label, &end, None, |g| {
            for (i, c) in cases.iter().enumerate() {
                g.label(&bodies[i]);
                g.f.fallthrough = bodies.get(i + 1).cloned();
                g.stmts(&c.body);
                if !g.f.terminated {
                    g.br(&end);
                }
            }
        });
        self.f.fallthrough = saved;
        self.label(&end);
    }

    fn type_switch(&mut self, bind: bool, x: &Expr, cases: &[CaseClause], label: Option<&str>) {
        let xt = self.info.tv[&x.id].ty;
        let v = self.expr(x);
        let word = self.type_word(xt, &v);
        let data = self.parts(xt, &v).1;
        let end = self.new_label("endswitch");
        let mut default = end.clone();
        // Per clause: block, type of the bound variable, and for a single type
        // the word needed to unpack it.
        let mut arms: Vec<(String, Ty, Option<String>)> = vec![];
        for c in cases {
            let body = self.new_label("case");
            let (mut bound, mut unpack) = (xt, None);
            if c.exprs.is_none() {
                default = body.clone();
            }
            let list = c.exprs.as_deref().unwrap_or(&[]);
            for e in list {
                let hit = if matches!(&unparen(e).kind, ExprKind::Ident(n) if n == "nil") {
                    self.val(&format!("icmp eq ptr {word}, null"))
                } else {
                    let t = self.info.tv[&unparen(e).id].ty;
                    let (hit, w) = self.type_matches(&word, t);
                    if list.len() == 1 {
                        (bound, unpack) = (t, Some(w));
                    }
                    hit
                };
                let next = self.new_label("next");
                self.cond_br(&hit, &body, &next);
                self.label(&next);
            }
            arms.push((body, bound, unpack));
        }
        self.br(&default);
        self.with_target(label, &end, None, |g| {
            for (c, (body, t, unpack)) in cases.iter().zip(arms) {
                g.label(&body);
                if bind {
                    let v = match unpack {
                        Some(w) => g.unpack(&data, &w, t),
                        None => v.clone(),
                    };
                    let o = g.info.defs[&c.pos];
                    g.declare(o, &v, t);
                }
                g.stmts(&c.body);
                if !g.f.terminated {
                    g.br(&end);
                }
            }
        });
        self.label(&end);
    }

    fn select(&mut self, cases: &[CommClause], label: Option<&str>) {
        let comms: Vec<_> = cases.iter().filter_map(|c| c.comm.as_ref()).collect();
        let n = comms.len();
        let arr = self.alloca_ll(&format!("[{n} x {{ptr, ptr, i64}}]"), 8);
        let mut slots = vec![];
        for (i, comm) in comms.iter().enumerate() {
            let (ch, elem, send, t) = match &comm.kind {
                StmtKind::Send(c, v) => {
                    let t = self.elem(self.info.tv[&c.id].ty);
                    let c = self.expr(c);
                    let v = self.expr_as(v, t);
                    let a = self.alloca(t);
                    self.store(t, &v, &a);
                    (c, a, 1, t)
                }
                other => {
                    let r = match other {
                        StmtKind::Expr(r) => r,
                        StmtKind::Assign { rhs, .. } | StmtKind::Define { rhs, .. } => &rhs[0],
                        _ => unreachable!(),
                    };
                    let ExprKind::Unary(_, c) = &unparen(r).kind else { unreachable!() };
                    let t = self.elem(self.info.tv[&c.id].ty);
                    (self.expr(c), self.alloca(t), 0, t)
                }
            };
            for (o, v, ll) in [(0, &ch, "ptr"), (8, &elem, "ptr"), (16, &send.to_string(), "i64")] {
                let a = self.offset(&arr, 24 * i as u64 + o);
                self.emit(&format!("store {ll} {v}, ptr {a}"));
            }
            slots.push((elem, t));
        }
        let ok = self.alloca_ll("i8", 1);
        let block = (n == cases.len()) as u8;
        let chosen = self.val(&format!("call i64 @rt_select(ptr {arr}, i64 {n}, i8 zeroext {block}, ptr {ok})"));
        let (end, never) = (self.new_label("endselect"), self.new_label("never"));
        let bodies: Vec<_> = cases.iter().map(|_| self.new_label("comm")).collect();
        let (mut default, mut arms, mut i) = (never.clone(), String::new(), 0);
        for (c, b) in cases.iter().zip(&bodies) {
            if c.comm.is_some() {
                arms += &format!(" i64 {i}, label %{b}");
                i += 1;
            } else {
                default = b.clone();
            }
        }
        self.term(&format!("switch i64 {chosen}, label %{default} [{arms}]"));
        self.label(&never);
        self.term("unreachable");
        self.with_target(label, &end, None, |g| {
            let mut i = 0;
            for (c, b) in cases.iter().zip(&bodies) {
                g.label(b);
                if let Some(comm) = &c.comm {
                    let (elem, t) = slots[i].clone();
                    i += 1;
                    if let StmtKind::Assign { lhs, .. } | StmtKind::Define { lhs, .. } = &comm.kind {
                        let mut vals = vec![(g.load(t, &elem), t)];
                        if lhs.len() == 2 {
                            vals.push((g.val(&format!("load i8, ptr {ok}")), Basic::Bool.ty()));
                        }
                        let define = matches!(comm.kind, StmtKind::Define { .. });
                        g.set(define, lhs.iter().zip(vals).map(|(l, (v, t))| (Some(l), v, t)).collect());
                    }
                }
                g.stmts(&c.body);
                if !g.f.terminated {
                    g.br(&end);
                }
            }
        });
        self.label(&end);
    }

    /// Sets iteration variables or the targets of a receive. Like any
    /// assignment, it evaluates the operands of all targets first.
    fn set(&mut self, define: bool, targets: Vec<(Option<&Expr>, String, Ty)>) {
        let targets: Vec<_> = targets.into_iter().filter_map(|(e, v, t)| Some((e?, v, t))).collect();
        if define {
            for (e, v, t) in targets {
                self.define_one(e, &v, t);
            }
            return;
        }
        let places: Vec<_> = targets.iter().map(|(e, ..)| self.place(e)).collect();
        for (p, (_, v, t)) in places.into_iter().zip(targets) {
            self.assign(p, &v, t);
        }
    }

    fn range(&mut self, key: Option<&Expr>, value: Option<&Expr>, define: bool, x: &Expr, body: &Block, label: Option<&str>) {
        let int = Basic::Int.ty();
        let xt = self.info.types.default_type(self.info.tv[&x.id].ty);
        let (b, next, end) = (self.new_label("body"), self.new_label("next"), self.new_label("endrange"));
        match *self.info.types.ukind(xt) {
            Kind::Map(k, v) => {
                let m = self.expr(x);
                let it = self.alloca_ll("[8 x i64]", 8);
                self.emit(&format!("call void @rt_mapiter(ptr {it}, ptr {m})"));
                self.label(&next);
                let more = self.val(&format!("call i8 @rt_mapnext(ptr {it})"));
                let c = self.val(&format!("icmp ne i8 {more}, 0"));
                self.cond_br(&c, &b, &end);
                self.label(&b);
                let mut targets = vec![];
                for (e, t, off) in [(key, k, 48), (value, v, 56)] {
                    if e.is_some() {
                        let a = self.offset(&it, off);
                        let p = self.val(&format!("load ptr, ptr {a}"));
                        targets.push((e, self.load(t, &p), t));
                    }
                }
                self.set(define, targets);
            }
            Kind::Chan(_, t) => {
                let c = self.expr(x);
                let slot = self.alloca(t);
                self.label(&next);
                let ok = self.val(&format!("call i8 @rt_recv(ptr {c}, ptr {slot})"));
                let ok = self.val(&format!("icmp ne i8 {ok}, 0"));
                self.cond_br(&ok, &b, &end);
                self.label(&b);
                let v = self.load(t, &slot);
                self.set(define, vec![(key, v, t)]);
            }
            Kind::Basic(Basic::String) => {
                let s = self.expr(x);
                let (p, n) = self.parts(xt, &s);
                let after = self.alloca(int);
                self.emit(&format!("store i64 0, ptr {after}"));
                self.label(&next);
                let i = self.val(&format!("load i64, ptr {after}"));
                let c = self.val(&format!("icmp slt i64 {i}, {n}"));
                self.cond_br(&c, &b, &end);
                self.label(&b);
                let r = self.val(&format!("call i64 @rt_decode_rune(ptr {p}, i64 {n}, i64 {i})"));
                let w = self.val(&format!("lshr i64 {r}, 32"));
                let j = self.val(&format!("add i64 {i}, {w}"));
                self.emit(&format!("store i64 {j}, ptr {after}"));
                let r = self.val(&format!("trunc i64 {r} to i32"));
                self.set(define, vec![(key, i, int), (value, r, Basic::Int32.ty())]);
            }
            _ => return self.range_counted(key, value, define, x, xt, body, label, [&b, &next, &end]),
        }
        self.with_target(label, &end, Some(&next), |g| g.stmts(&body.stmts));
        if !self.f.terminated {
            self.br(&next);
        }
        self.label(&end);
    }

    /// Integers, slices, arrays and pointers to arrays.
    #[allow(clippy::too_many_arguments)]
    fn range_counted(
        &mut self, key: Option<&Expr>, value: Option<&Expr>, define: bool, x: &Expr, xt: Ty, body: &Block,
        label: Option<&str>, [b, next, end]: [&str; 3],
    ) {
        let int = Basic::Int.ty();
        let value = value.filter(|v| !matches!(&v.kind, ExprKind::Ident(n) if n == "_"));
        let (n, base, kt) = match *self.info.types.ukind(xt) {
            Kind::Slice(t) => {
                let s = self.expr(x);
                let (p, n) = self.parts(xt, &s);
                (n, Some((p, t)), int)
            }
            Kind::Array(n, t) => {
                // Ranges over a copy, which is not evaluated if len(x) is constant
                // and the elements are not used.
                let base = (value.is_some() || has_call(x)).then(|| {
                    let v = self.expr(x);
                    (self.spill(xt, &v), t)
                });
                (n.to_string(), base, int)
            }
            Kind::Pointer(a) => {
                let Kind::Array(n, t) = *self.info.types.ukind(a) else { unreachable!() };
                let p = self.expr(x);
                if value.is_some() && n > 0 {
                    self.nil_check(&p);
                }
                (n.to_string(), Some((p, t)), int)
            }
            _ => (self.expr(x), None, xt),
        };
        let ll = self.llty(kt);
        let top = self.new_label("range");
        let i = self.alloca(kt);
        self.emit(&format!("store {ll} 0, ptr {i}"));
        self.label(&top);
        let iv = self.val(&format!("load {ll}, ptr {i}"));
        let lt = if self.info.types.is_unsigned(kt) { "ult" } else { "slt" };
        let c = self.val(&format!("icmp {lt} {ll} {iv}, {n}"));
        self.cond_br(&c, b, end);
        self.label(b);
        let mut targets = vec![(key, iv.clone(), kt)];
        if let (Some(_), Some((p, t))) = (value, base) {
            let a = self.element(&p, t, &iv);
            targets.push((value, self.load(t, &a), t));
        }
        self.set(define, targets);
        self.with_target(label, end, Some(next), |g| g.stmts(&body.stmts));
        self.label(next);
        let iv = self.val(&format!("load {ll}, ptr {i}"));
        let iv = self.val(&format!("add {ll} {iv}, 1"));
        self.emit(&format!("store {ll} {iv}, ptr {i}"));
        self.br(&top);
        self.label(end);
    }
}
