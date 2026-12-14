//! Statement checking.

use crate::check::*;
use crate::types::*;
use dyigo_syntax::{ast::*, parser::unparen, Pos};
use std::collections::HashMap;

#[derive(Clone, Default)]
struct Ctx {
    break_ok: bool,
    continue_ok: bool,
    fallthrough_ok: bool,
    /// Enclosing labels and whether each labels a loop.
    labels: Vec<(String, bool)>,
}

impl Checker {
    pub(crate) fn func_body(&mut self, recv: Option<(&Param, Ty)>, ft: &FuncType, sig: Ty, body: &Block, pos: Pos) -> R<()> {
        let Kind::Func(sig) = self.info.types.kind(sig).clone() else { unreachable!() };
        let named_results = ft.results.first().is_some_and(|r| r.name.is_some());
        self.func.push(FuncCtx { results: sig.results.clone(), named_results, pos });
        self.scopes.push(HashMap::new());
        let used = ObjKind::Var { global: false, func: self.func.len() as u32, escapes: false, used: true };
        let params = recv.into_iter().chain(ft.params.iter().zip(sig.params.iter().copied())).chain(ft.results.iter().zip(sig.results.iter().copied()));
        for (p, t) in params {
            if let Some(n) = &p.name {
                self.declare(n, used.clone(), t)?;
            }
        }
        let iota = self.iota.take();
        self.stmts(&body.stmts, &Ctx::default())?;
        self.iota = iota;
        let mut labels = HashMap::new();
        collect_labels(&body.stmts, &mut labels)?;
        check_gotos(&body.stmts, &mut labels)?;
        if let Some((n, (p, _))) = labels.iter().filter(|l| !l.1 .1).min_by_key(|l| l.1 .0) {
            return err(*p, format!("label {n} defined and not used"));
        }
        self.close_scope()?;
        if !sig.results.is_empty() && !terminates_list(&body.stmts) {
            return err(body.end, "missing return");
        }
        self.func.pop();
        Ok(())
    }

    fn close_scope(&mut self) -> R<()> {
        let s = self.scopes.pop().unwrap();
        let mut unused: Vec<_> = s
            .values()
            .map(|o| &self.info.objs[*o as usize])
            .filter(|o| matches!(o.kind, ObjKind::Var { global: false, used: false, .. }))
            .collect();
        unused.sort_by_key(|o| o.pos);
        match unused.first() {
            Some(o) => err(o.pos, format!("declared and not used: {}", o.name)),
            None => Ok(()),
        }
    }

    fn scoped(&mut self, f: impl FnOnce(&mut Self) -> R<()>) -> R<()> {
        self.scopes.push(HashMap::new());
        f(self)?;
        self.close_scope()
    }

    fn stmts(&mut self, v: &[Stmt], c: &Ctx) -> R<()> {
        for (i, s) in v.iter().enumerate() {
            let mut c = c.clone();
            c.fallthrough_ok &= i + 1 == v.len();
            self.stmt(s, &c)?;
        }
        Ok(())
    }
    fn block(&mut self, b: &Block, c: &Ctx) -> R<()> {
        let c = Ctx { fallthrough_ok: false, ..c.clone() };
        self.scoped(|s| s.stmts(&b.stmts, &c))
    }

    fn stmt(&mut self, s: &Stmt, c: &Ctx) -> R<()> {
        match &s.kind {
            StmtKind::Empty => Ok(()),
            StmtKind::Expr(e) => self.expr_stmt(e),
            StmtKind::Send(ch, v) => {
                let t = self.expr(ch)?;
                match self.info.types.ukind(t.ty) {
                    Kind::Chan(ChanDir::Recv, _) => err(s.pos, format!("invalid operation: cannot send to receive-only channel {}", self.describe(ch, &t))),
                    Kind::Chan(_, e) => {
                        let e = *e;
                        self.assign_expr(v, e, "send")
                    }
                    _ => err(s.pos, format!("invalid operation: cannot send to non-channel {}", self.describe(ch, &t))),
                }
            }
            StmtKind::IncDec(x, inc) => {
                let t = self.expr(x)?;
                if !self.info.types.is_numeric(t.ty) {
                    return err(x.pos, format!("invalid operation: {}{} (non-numeric type {})", text(x), if *inc { "++" } else { "--" }, self.info.types.name(t.ty)));
                }
                self.check_lhs(x, &t)
            }
            StmtKind::Assign { op: Some(op), lhs, rhs } => {
                let fake = Expr { id: u32::MAX - s.pos, pos: s.pos, end: s.pos, kind: ExprKind::Binary(*op, Box::new(lhs[0].clone()), Box::new(rhs[0].clone())) };
                let mut r = self.binary(&fake, *op, &lhs[0], &rhs[0])?;
                let t = self.expr(&lhs[0])?;
                self.check_lhs(&lhs[0], &t)?;
                if self.info.types.is_untyped(r.ty) {
                    return self.assign(&mut r, &fake, t.ty, "assignment");
                }
                Ok(())
            }
            StmtKind::Assign { op: None, lhs, rhs } => self.assignment(s.pos, lhs, rhs),
            StmtKind::Define { lhs, rhs } => self.define(s.pos, lhs, rhs),
            StmtKind::Go(x) | StmtKind::Defer(x) => {
                let what = if matches!(s.kind, StmtKind::Go(_)) { "go" } else { "defer" };
                if what == "defer" {
                    let p = self.func.last().unwrap().pos;
                    self.info.defers.insert(p);
                }
                let ExprKind::Call { fun, .. } = &x.kind else { unreachable!() };
                let t = self.raw(x, None)?;
                let f = self.info.tv[&fun.id].mode;
                match f {
                    Mode::Type => err(x.pos, format!("{what} requires function call, not conversion")),
                    Mode::Builtin(Builtin::Append | Builtin::Cap | Builtin::Len | Builtin::Make | Builtin::New | Builtin::Max | Builtin::Min) => {
                        err(x.pos, format!("{what} discards result of {}", self.describe(x, &t)))
                    }
                    _ => Ok(()),
                }
            }
            StmtKind::Return(v) => self.ret(s.pos, v),
            StmtKind::Break(l) => match l {
                Some(l) if !c.labels.iter().any(|x| x.0 == l.name) => err(l.pos, format!("invalid break label {}", l.name)),
                None if !c.break_ok => err(s.pos, "break is not in a loop, switch, or select"),
                _ => Ok(()),
            },
            StmtKind::Continue(l) => match l {
                Some(l) if !c.labels.iter().any(|x| x.0 == l.name && x.1) => err(l.pos, format!("invalid continue label {}", l.name)),
                None if !c.continue_ok => err(s.pos, "continue is not in a loop"),
                _ => Ok(()),
            },
            StmtKind::Goto(_) => Ok(()),
            StmtKind::Fallthrough => {
                if c.fallthrough_ok { Ok(()) } else { err(s.pos, "fallthrough statement out of place") }
            }
            StmtKind::Block(b) => self.block(b, c),
            StmtKind::If { init, cond, then, els } => {
                let c = Ctx { fallthrough_ok: false, ..c.clone() };
                self.scoped(|s| {
                    s.init(init, &c)?;
                    s.condition(cond, "if")?;
                    s.block(then, &c)?;
                    if let Some(e) = els {
                        s.stmt(e, &c)?;
                    }
                    Ok(())
                })
            }
            StmtKind::Switch { init, tag, cases } => {
                let c = Ctx { break_ok: true, ..c.clone() };
                self.scoped(|s| {
                    s.init(init, &c)?;
                    if let Some(t) = tag {
                        let t = s.default_expr(t)?;
                        if !s.info.types.comparable(t.ty) && !s.info.types.has_nil(t.ty) {
                            return err(tag.as_ref().unwrap().pos, format!("cannot switch on {}", text(tag.as_ref().unwrap())));
                        }
                    }
                    s.one_default(cases.iter().map(|c| (c.pos, c.exprs.is_none())))?;
                    let mut seen: Vec<(crate::Const, Ty)> = vec![];
                    for (i, cl) in cases.iter().enumerate() {
                        for e in cl.exprs.iter().flatten() {
                            match tag {
                                Some(t) => {
                                    let fake = Expr { id: u32::MAX - e.pos, pos: e.pos, end: e.pos, kind: ExprKind::Binary(BinOp::Eq, Box::new(e.clone()), Box::new(t.clone())) };
                                    // The tag keeps its recorded type.
                                    let saved = s.info.tv[&t.id].clone();
                                    let r = s.case_value(&fake, e, t, &saved);
                                    s.info.tv.insert(t.id, saved);
                                    r?;
                                }
                                None => s.condition(e, "case")?,
                            }
                            let tv = &s.info.tv[&e.id];
                            if let (Some(v), true) = (&tv.val, tag.is_some()) {
                                let key = (v.clone(), tv.ty);
                                if seen.contains(&key) {
                                    return err(e.pos, format!("duplicate case {} in expression switch", text(e)));
                                }
                                seen.push(key);
                            }
                        }
                        let cc = Ctx { fallthrough_ok: i + 1 < cases.len(), ..c.clone() };
                        s.scoped(|s| s.stmts(&cl.body, &cc))?;
                    }
                    Ok(())
                })
            }
            StmtKind::TypeSwitch { init, bind, x, cases } => {
                let c = Ctx { break_ok: true, fallthrough_ok: false, ..c.clone() };
                self.scoped(|s| s.type_switch(init, bind.as_ref(), x, cases, &c))
            }
            StmtKind::Select(cases) => {
                let c = Ctx { break_ok: true, fallthrough_ok: false, ..c.clone() };
                self.one_default(cases.iter().map(|c| (c.pos, c.comm.is_none())))?;
                for cl in cases {
                    self.scoped(|s| {
                        if let Some(comm) = &cl.comm {
                            let recv = |e: &Expr| matches!(unparen(e).kind, ExprKind::Unary(UnOp::Recv, _));
                            let ok = match &comm.kind {
                                StmtKind::Send(..) => true,
                                StmtKind::Expr(e) => recv(e),
                                StmtKind::Assign { op: None, lhs, rhs } | StmtKind::Define { lhs, rhs } => rhs.len() == 1 && lhs.len() <= 2 && recv(&rhs[0]),
                                _ => false,
                            };
                            if !ok {
                                return err(comm.pos, "select case must be send or receive (possibly with assignment)");
                            }
                            s.stmt(comm, &c)?;
                        }
                        s.stmts(&cl.body, &c)
                    })?;
                }
                Ok(())
            }
            StmtKind::For { init, cond, post, body } => {
                let c = Ctx { break_ok: true, continue_ok: true, fallthrough_ok: false, ..c.clone() };
                self.scoped(|s| {
                    s.init(init, &c)?;
                    if let Some(e) = cond {
                        s.condition(e, "for")?;
                    }
                    if let Some(p) = post {
                        s.stmt(p, &c)?;
                    }
                    s.block(body, &c)
                })
            }
            StmtKind::Range { key, value, define, x, body } => {
                let c = Ctx { break_ok: true, continue_ok: true, fallthrough_ok: false, ..c.clone() };
                self.scoped(|s| s.range(key.as_ref(), value.as_ref(), *define, x, body, &c))
            }
            StmtKind::Labeled(l, st) => {
                let mut c = c.clone();
                let is_loop = matches!(st.kind, StmtKind::For { .. } | StmtKind::Range { .. });
                let breakable = is_loop || matches!(st.kind, StmtKind::Switch { .. } | StmtKind::TypeSwitch { .. } | StmtKind::Select(_));
                if breakable {
                    c.labels.push((l.name.clone(), is_loop));
                }
                self.stmt(st, &c)
            }
            StmtKind::Decl(decls) => {
                for d in decls {
                    match d {
                        Decl::Type(t) => self.type_decl(t)?,
                        Decl::Const(s) => {
                            // All names of a spec enter scope after it.
                            for i in 0..s.names.len() {
                                self.const_decl(s, i)?;
                            }
                        }
                        Decl::Var(v) => self.local_vars(v)?,
                        Decl::Func(_) => unreachable!(),
                    }
                }
                Ok(())
            }
        }
    }

    fn case_value(&mut self, fake: &Expr, e: &Expr, t: &Expr, tag: &TV) -> R<()> {
        // Check `e == tag` with the tag's type already fixed.
        let mut op = self.expr(e)?;
        if self.info.types.is_untyped(op.ty) {
            return self.convert_untyped(&mut op, e, tag.ty).or_else(|_| {
                err(e.pos, format!("invalid case {} in switch on {} (mismatched types {} and {})", text(e), text(t), self.info.types.name(op.ty), self.info.types.name(tag.ty)))
            });
        }
        self.binary(fake, BinOp::Eq, e, t).map(|_| ()).map_err(|mut x| {
            if x.msg.contains("mismatched types") {
                x.msg = format!("invalid case {} in switch on {} (mismatched types {} and {})", text(e), text(t), self.info.types.name(op.ty), self.info.types.name(tag.ty));
            }
            x
        })
    }

    fn one_default(&self, it: impl Iterator<Item = (Pos, bool)>) -> R<()> {
        match it.filter(|c| c.1).nth(1) {
            Some((p, _)) => err(p, "multiple defaults in switch or select"),
            None => Ok(()),
        }
    }

    fn init(&mut self, s: &Option<Box<Stmt>>, c: &Ctx) -> R<()> {
        s.as_ref().map_or(Ok(()), |s| self.stmt(s, c))
    }

    fn condition(&mut self, e: &Expr, what: &str) -> R<()> {
        let op = self.default_expr(e)?;
        if !self.info.types.is_bool(op.ty) {
            return err(e.pos, format!("non-boolean condition in {what} statement"));
        }
        Ok(())
    }

    fn expr_stmt(&mut self, e: &Expr) -> R<()> {
        let op = self.raw(e, None)?;
        let ok = match &unparen(e).kind {
            ExprKind::Call { fun, .. } => !matches!(
                self.info.tv[&fun.id].mode,
                Mode::Type | Mode::Builtin(Builtin::Append | Builtin::Cap | Builtin::Len | Builtin::Make | Builtin::New | Builtin::Max | Builtin::Min)
            ),
            ExprKind::Unary(UnOp::Recv, _) => true,
            _ => false,
        };
        if !ok {
            return err(e.pos, format!("{} is not used", self.describe(e, &op)));
        }
        Ok(())
    }

    fn check_lhs(&mut self, e: &Expr, op: &TV) -> R<()> {
        match op.mode {
            Mode::Var | Mode::MapIndex => Ok(()),
            _ => err(e.pos, format!("cannot assign to {} (neither addressable nor a map index expression)", self.describe(e, op))),
        }
    }

    /// The type of an assignment target, or `None` for `_`.
    fn lhs(&mut self, e: &Expr) -> R<Option<Ty>> {
        if let ExprKind::Ident(n) = &unparen(e).kind {
            if n == "_" {
                return Ok(None);
            }
            // Assigning does not count as use.
            let o = self.lookup(n, e.pos)?;
            let was = matches!(self.info.objs[o as usize].kind, ObjKind::Var { used: true, .. });
            let op = self.expr(e)?;
            if let ObjKind::Var { used, .. } = &mut self.info.objs[o as usize].kind {
                *used = was;
            }
            self.check_lhs(e, &op)?;
            return Ok(Some(op.ty));
        }
        let op = self.expr(e)?;
        self.check_lhs(e, &op)?;
        Ok(Some(op.ty))
    }

    fn mismatch<T>(&self, pos: Pos, l: usize, rhs: &[Expr], r: usize) -> R<T> {
        let vars = if l == 1 { "variable" } else { "variables" };
        let vals = if r == 1 { "value" } else { "values" };
        match rhs {
            [Expr { kind: ExprKind::Call { fun, .. }, .. }] => err(pos, format!("assignment mismatch: {l} {vars} but {}() returns {r} {vals}", text(fun))),
            _ => err(pos, format!("assignment mismatch: {l} {vars} but {r} {vals}")),
        }
    }

    fn assignment(&mut self, pos: Pos, lhs: &[Expr], rhs: &[Expr]) -> R<()> {
        if lhs.len() == rhs.len() {
            for (l, r) in lhs.iter().zip(rhs) {
                match self.lhs(l)? {
                    Some(t) => self.assign_expr(r, t, "assignment")?,
                    None => {
                        let op = self.expr(r)?;
                        if op.mode == Mode::Nil {
                            return err(r.pos, "use of untyped nil in assignment");
                        }
                        self.default_expr(r)?;
                    }
                }
            }
            return Ok(());
        }
        if rhs.len() != 1 {
            return self.mismatch(pos, lhs.len(), rhs, rhs.len());
        }
        let tys = self.expr_multi(&rhs[0], lhs.len())?;
        if tys.len() != lhs.len() {
            return self.mismatch(pos, lhs.len(), rhs, tys.len());
        }
        for (l, t) in lhs.iter().zip(tys) {
            if let Some(lt) = self.lhs(l)? {
                self.check_assignable(t, lt, l.pos, "assignment")?;
            }
        }
        Ok(())
    }

    fn define(&mut self, pos: Pos, lhs: &[Expr], rhs: &[Expr]) -> R<()> {
        let tys = if lhs.len() == rhs.len() {
            let mut tys = vec![];
            for (l, r) in lhs.iter().zip(rhs) {
                // An existing variable gives the value its type.
                match self.redeclared(l)? {
                    Some(t) => {
                        self.assign_expr(r, t, "assignment")?;
                        tys.push(t);
                    }
                    None => {
                        let mut op = self.expr(r)?;
                        let t = self.var_type(r, &op)?;
                        self.convert_untyped(&mut op, r, t)?;
                        tys.push(t);
                    }
                }
            }
            tys
        } else {
            if rhs.len() != 1 {
                return self.mismatch(pos, lhs.len(), rhs, rhs.len());
            }
            let tys = self.expr_multi(&rhs[0], lhs.len())?;
            if tys.len() != lhs.len() {
                return self.mismatch(pos, lhs.len(), rhs, tys.len());
            }
            for (l, t) in lhs.iter().zip(&tys) {
                if let Some(lt) = self.redeclared(l)? {
                    self.check_assignable(*t, lt, l.pos, "assignment")?;
                }
            }
            tys
        };
        let mut new = false;
        for (i, (l, t)) in lhs.iter().zip(tys).enumerate() {
            let ExprKind::Ident(n) = &l.kind else { unreachable!() };
            if n != "_" && lhs[..i].iter().any(|p| matches!(&p.kind, ExprKind::Ident(m) if m == n)) {
                return err(l.pos, format!("{n} repeated on left side of :="));
            }
            if self.redeclared(l)?.is_some() {
                let o = self.scopes.last().unwrap()[n];
                self.info.uses.insert(l.id, o);
                let t = self.info.objs[o as usize].ty;
                self.info.tv.insert(l.id, TV { mode: Mode::Var, ty: t, val: None });
                continue;
            }
            let t = self.info.types.default_type(t);
            let id = Ident { pos: l.pos, name: n.clone() };
            let kind = self.local_var();
            self.declare(&id, kind, t)?;
            new |= n != "_";
        }
        if !new {
            return err(pos, "no new variables on left side of :=");
        }
        Ok(())
    }
    fn redeclared(&mut self, l: &Expr) -> R<Option<Ty>> {
        let ExprKind::Ident(n) = &l.kind else {
            return err(l.pos, format!("non-name {} on left side of :=", text(l)));
        };
        Ok(self.scopes.last().unwrap().get(n).map(|o| self.info.objs[*o as usize].ty))
    }

    fn local_vars(&mut self, v: &ValueSpec) -> R<()> {
        let declared = match &v.ty {
            Some(t) => Some(self.ty(t)?),
            None => None,
        };
        let mut tys = vec![];
        if v.values.is_empty() {
            tys = vec![declared.unwrap(); v.names.len()];
        } else if v.values.len() == v.names.len() {
            for x in &v.values {
                let t = match declared {
                    Some(t) => {
                        self.assign_expr(x, t, "variable declaration")?;
                        t
                    }
                    None => {
                        let mut op = self.expr(x)?;
                        let t = self.var_type(x, &op)?;
                        self.convert_untyped(&mut op, x, t)?;
                        t
                    }
                };
                tys.push(t);
            }
        } else {
            if v.values.len() != 1 {
                return self.mismatch(v.pos, v.names.len(), &v.values, v.values.len());
            }
            let r = self.expr_multi(&v.values[0], v.names.len())?;
            if r.len() != v.names.len() {
                return self.mismatch(v.pos, v.names.len(), &v.values, r.len());
            }
            for t in r {
                if let Some(d) = declared {
                    self.check_assignable(t, d, v.pos, "variable declaration")?;
                }
                tys.push(declared.unwrap_or_else(|| self.info.types.default_type(t)));
            }
        }
        for (n, t) in v.names.iter().zip(tys) {
            let kind = self.local_var();
            self.declare(n, kind, t)?;
        }
        Ok(())
    }

    fn ret(&mut self, pos: Pos, v: &[Expr]) -> R<()> {
        let f = self.func.last().unwrap();
        let want = f.results.clone();
        if v.is_empty() {
            if want.is_empty() || f.named_results {
                return Ok(());
            }
            return err(pos, format!("not enough return values\n\thave ()\n\twant {}", self.tuple_name(&want)));
        }
        if want.is_empty() {
            return err(v[0].pos, "too many return values");
        }
        if v.len() == want.len() {
            for (x, t) in v.iter().zip(&want) {
                self.assign_expr(x, *t, "return statement")?;
            }
            return Ok(());
        }
        let have = if v.len() == 1 {
            self.expr_multi(&v[0], 1)?
        } else {
            let mut h = vec![];
            for x in v {
                h.push(self.expr(x)?.ty);
            }
            h
        };
        if have.len() == want.len() && v.len() == 1 {
            for (t, w) in have.iter().zip(&want) {
                self.check_assignable(*t, *w, v[0].pos, "return statement")?;
            }
            return Ok(());
        }
        let few = if have.len() < want.len() { "not enough" } else { "too many" };
        err(v[0].pos, format!("{few} return values\n\thave {}\n\twant {}", self.tuple_name(&have), self.tuple_name(&want)))
    }
    fn tuple_name(&self, v: &[Ty]) -> String {
        format!("({})", v.iter().map(|t| if self.info.types.is_untyped(*t) && self.info.types.is_numeric(*t) { "number".into() } else { self.info.types.name(*t) }).collect::<Vec<_>>().join(", "))
    }

    fn type_switch(&mut self, init: &Option<Box<Stmt>>, bind: Option<&Ident>, x: &Expr, cases: &[CaseClause], c: &Ctx) -> R<()> {
        self.init(init, c)?;
        let op = self.expr(x)?;
        if !self.info.types.is_interface(op.ty) {
            return err(x.pos, format!("{} is not an interface", self.describe(x, &op)));
        }
        self.one_default(cases.iter().map(|c| (c.pos, c.exprs.is_none())))?;
        if bind.is_some_and(|b| b.name == "_") {
            return err(bind.unwrap().pos, "no new variable on left side of :=");
        }
        let mut seen: Vec<Option<Ty>> = vec![];
        let mut vars = vec![];
        for cl in cases {
            let mut tys = vec![];
            for e in cl.exprs.iter().flatten() {
                let nil = matches!(&unparen(e).kind, ExprKind::Ident(n) if n == "nil");
                let t = if nil { None } else { Some(self.ty(e)?) };
                if let Some(t) = t {
                    self.check_impossible(x, op.ty, t, e.pos).map_err(|mut er| {
                        er.msg = er.msg.replace("impossible type assertion:", "impossible type switch case:");
                        er
                    })?;
                }
                if seen.contains(&t) {
                    return err(e.pos, format!("duplicate case {} in type switch", text(e)));
                }
                seen.push(t);
                tys.push(t);
            }
            self.scoped(|s| {
                if let Some(b) = bind {
                    let t = match tys[..] {
                        [Some(t)] => t,
                        _ => op.ty,
                    };
                    let mut kind = s.local_var();
                    if let ObjKind::Var { used, .. } = &mut kind {
                        *used = false;
                    }
                    let id = Ident { pos: cl.pos, name: b.name.clone() };
                    vars.push(s.declare(&id, kind, t)?);
                }
                s.stmts(&cl.body, c)?;
                // Unused is reported once for all clauses below.
                if let Some(o) = vars.last().filter(|_| bind.is_some()) {
                    let ObjKind::Var { used, .. } = s.info.objs[*o as usize].kind else { unreachable!() };
                    s.scopes.last_mut().unwrap().remove(&bind.unwrap().name);
                    let _ = used;
                }
                Ok(())
            })?;
        }
        if let Some(b) = bind {
            if !vars.iter().any(|o| matches!(self.info.objs[*o as usize].kind, ObjKind::Var { used: true, .. })) {
                return err(b.pos, format!("declared and not used: {}", b.name));
            }
        }
        Ok(())
    }

    fn range(&mut self, key: Option<&Expr>, value: Option<&Expr>, define: bool, x: &Expr, body: &Block, c: &Ctx) -> R<()> {
        let mut op = self.expr(x)?;
        let int = Basic::Int.ty();
        let (k, v) = match self.info.types.ukind(op.ty).clone() {
            Kind::Basic(Basic::String | Basic::UntypedString) => {
                self.convert_untyped(&mut op, x, Basic::String.ty())?;
                (int, Some(Basic::Int32.ty()))
            }
            Kind::Slice(t) | Kind::Array(_, t) => (int, Some(t)),
            Kind::Pointer(p) => match self.info.types.ukind(p) {
                Kind::Array(_, t) => (int, Some(*t)),
                _ => return err(x.pos, format!("cannot range over {}", self.describe(x, &op))),
            },
            Kind::Map(k, v) => (k, Some(v)),
            Kind::Chan(ChanDir::Send, _) => return err(x.pos, format!("cannot range over {}: receive from send-only channel", self.describe(x, &op))),
            Kind::Chan(_, t) => (t, None),
            Kind::Func(_) => return unsupported(x.pos, "range over func"),
            Kind::Basic(_) if self.info.types.is_integer(op.ty) || op.val.as_ref().is_some_and(|v| v.to_int().is_some()) => {
                let t = match key {
                    Some(k) if !define && self.info.types.is_untyped(op.ty) => self.lhs(k)?.unwrap_or(int),
                    _ => self.info.types.default_type(op.ty),
                };
                self.convert_untyped(&mut op, x, t)?;
                (t, None)
            }
            _ => return err(x.pos, format!("cannot range over {}", self.describe(x, &op))),
        };
        if value.is_some() && v.is_none() {
            return err(value.unwrap().pos, format!("range over {} permits only one iteration variable", self.describe(x, &op)));
        }
        for (e, t) in [(key, Some(k)), (value, v)] {
            let Some(e) = e else { continue };
            let t = t.unwrap();
            if define {
                let ExprKind::Ident(n) = &e.kind else { return err(e.pos, format!("non-name {} on left side of :=", text(e))) };
                let kind = self.local_var();
                self.declare(&Ident { pos: e.pos, name: n.clone() }, kind, t)?;
            } else if let Some(lt) = self.lhs(e)? {
                self.check_assignable(t, lt, e.pos, "range clause")?;
            }
        }
        self.block(body, c)
    }
}

// ---- labels

type Labels = HashMap<String, (Pos, bool)>;

fn children(s: &Stmt, f: &mut dyn FnMut(&[Stmt]) -> R<()>) -> R<()> {
    let one = std::slice::from_ref::<Stmt>;
    match &s.kind {
        StmtKind::Block(b) => f(&b.stmts),
        StmtKind::If { then, els, .. } => {
            f(&then.stmts)?;
            els.as_ref().map_or(Ok(()), |e| f(one(e)))
        }
        StmtKind::Switch { cases, .. } | StmtKind::TypeSwitch { cases, .. } => cases.iter().try_for_each(|c| f(&c.body)),
        StmtKind::Select(cases) => cases.iter().try_for_each(|c| f(&c.body)),
        StmtKind::For { body, .. } | StmtKind::Range { body, .. } => f(&body.stmts),
        StmtKind::Labeled(_, s) => f(one(s)),
        _ => Ok(()),
    }
}

fn collect_labels(v: &[Stmt], out: &mut Labels) -> R<()> {
    for s in v {
        if let StmtKind::Labeled(l, _) = &s.kind {
            if l.name != "_" && out.insert(l.name.clone(), (l.pos, false)).is_some() {
                return err(l.pos, format!("label {} already declared", l.name));
            }
        }
        children(s, &mut |c| collect_labels(c, out))?;
    }
    Ok(())
}

fn check_gotos(v: &[Stmt], labels: &mut Labels) -> R<()> {
    for s in v {
        match &s.kind {
            StmtKind::Goto(l) | StmtKind::Break(Some(l)) | StmtKind::Continue(Some(l)) => match labels.get_mut(&l.name) {
                Some(x) => x.1 = true,
                None => return err(l.pos, format!("label {} not defined", l.name)),
            },
            _ => {}
        }
        children(s, &mut |c| check_gotos(c, labels))?;
    }
    Ok(())
}

// ---- terminating statements (spec, "Terminating statements")

fn terminates_list(v: &[Stmt]) -> bool {
    v.last().is_some_and(|s| terminates(s, None))
}

fn terminates(s: &Stmt, label: Option<&str>) -> bool {
    match &s.kind {
        StmtKind::Return(_) | StmtKind::Goto(_) => true,
        StmtKind::Expr(e) => {
            matches!(&unparen(e).kind, ExprKind::Call { fun, .. } if matches!(&unparen(fun).kind, ExprKind::Ident(n) if n == "panic"))
        }
        StmtKind::Block(b) => terminates_list(&b.stmts),
        StmtKind::If { then, els: Some(e), .. } => terminates_list(&then.stmts) && terminates(e, None),
        StmtKind::For { cond: None, body, .. } => !has_break(&body.stmts, label, true),
        StmtKind::Labeled(l, s) => terminates(s, Some(&l.name)),
        StmtKind::Switch { cases, .. } | StmtKind::TypeSwitch { cases, .. } => {
            cases.iter().any(|c| c.exprs.is_none())
                && cases.iter().all(|c| {
                    (terminates_list(&c.body) || matches!(c.body.last(), Some(Stmt { kind: StmtKind::Fallthrough, .. }))) && !has_break(&c.body, label, true)
                })
        }
        StmtKind::Select(cases) => cases.iter().all(|c| terminates_list(&c.body) && !has_break(&c.body, label, true)),
        _ => false,
    }
}

fn has_break(v: &[Stmt], label: Option<&str>, implicit: bool) -> bool {
    v.iter().any(|s| match &s.kind {
        StmtKind::Break(None) => implicit,
        StmtKind::Break(Some(l)) => Some(l.name.as_str()) == label,
        _ => {
            let inner = implicit && !matches!(s.kind, StmtKind::For { .. } | StmtKind::Range { .. } | StmtKind::Switch { .. } | StmtKind::TypeSwitch { .. } | StmtKind::Select(_));
            let mut found = false;
            let _ = children(s, &mut |c| {
                found |= has_break(c, label, inner);
                Ok(())
            });
            found
        }
    })
}
