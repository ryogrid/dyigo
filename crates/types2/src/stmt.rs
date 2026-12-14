//! Port of types2/stmt.go.

use crate::check::{expr_name, refs, synthetic_expr, unparen};
use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use num_bigint::BigInt;
use dyigo_syntax::hash::HashMap;
use std::rc::Rc;

// Statement contexts (stmtContext): the permitted control flow statements, and
// details for better error messages.
pub const BREAK_OK: u32 = 1;
pub const CONTINUE_OK: u32 = 2;
pub const FALLTHROUGH_OK: u32 = 4;
pub const FINAL_SWITCH_CASE: u32 = 8;
pub const IN_TYPE_SWITCH: u32 = 16;

/// The case values seen in a switch, with positions and types. The same value
/// may appear with different types if the switch expression is an interface.
/// As in gc, only integers, floats and strings are checked for duplicates.
#[derive(Default)]
struct CaseValues {
    ints: HashMap<BigInt, Vec<(Pos, Ty)>>,
    strs: HashMap<Rc<[u8]>, Vec<(Pos, Ty)>>,
    floats: Vec<(Const, Vec<(Pos, Ty)>)>,
}

impl CaseValues {
    fn entry(&mut self, val: &Const, is_float: bool) -> Option<&mut Vec<(Pos, Ty)>> {
        Some(match val {
            Const::Int(n) => self.ints.entry(n.clone()).or_default(),
            Const::Str(s) => self.strs.entry(s.clone()).or_default(),
            Const::Bool(_) | Const::Unknown => return None,
            #[allow(unreachable_patterns)] // until Const has floats
            v if is_float => {
                let i = self.floats.iter().position(|(w, _)| w == v).unwrap_or_else(|| {
                    self.floats.push((v.clone(), vec![]));
                    self.floats.len() - 1
                });
                &mut self.floats[i].1
            }
            #[allow(unreachable_patterns)]
            _ => return None,
        })
    }
}

/// `StartPos` of a statement.
fn stmt_start(s: &Stmt) -> Pos {
    match &s.kind {
        StmtKind::Send(x, _) | StmtKind::IncDec(x, _) => x.start(),
        StmtKind::Assign { lhs, .. } | StmtKind::Define { lhs, .. } => lhs[0].start(),
        _ => s.pos,
    }
}

impl Checker {
    /// Checks a function body. `decl` is the package-level declaration it
    /// belongs to, or NIL.
    pub fn func_body(&mut self, decl: ObjId, sig: Ty, body: &'static Block, iota: Option<Const>) {
        assert!(!self.conf.ignore_func_bodies, "function body not ignored");
        let scope = self.sig(sig).scope;
        let env = Env { decl, scope, version: self.env.version, iota, sig, ..Env::default() };
        let saved = std::mem::replace(&mut self.env, env);

        self.stmt_list(0, &body.stmts);
        if self.env.has_label && !self.conf.ignore_branch_errors {
            self.labels(body);
        }
        if !self.sig(sig).results.is_empty() && !self.is_terminating_list(&body.stmts, "") {
            self.error(body.end, "missing return");
        }
        self.usage(scope);
        self.env = saved;
    }

    /// Reports unused variables.
    fn usage(&mut self, scope: ScopeId) {
        let local = |o: &ObjId| {
            let kind = &self.obj(*o).kind;
            matches!(kind, ObjKind::Var { kind, .. } if !matches!(kind, VarKind::RecvVar | VarKind::ParamVar | VarKind::ResultVar))
        };
        let vars = self.scope(scope).elems.values().copied();
        let mut unused: Vec<ObjId> = vars.filter(local).filter(|v| !self.used_vars.contains(v)).collect();
        unused.sort_by_key(|v| self.obj(*v).pos);
        for v in unused {
            self.soft_error(self.obj(v).pos, format!("declared and not used: {}", self.obj(v).name));
        }
        for s in self.scope(scope).children.clone() {
            // Function literals are handled by their own func_body.
            if !self.scope(s).is_func {
                self.usage(s);
            }
        }
    }

    pub fn stmt_list(&mut self, ctxt: u32, list: &'static [Stmt]) {
        let inner = ctxt & !FALLTHROUGH_OK;
        // Trailing empty statements do not matter for fallthrough.
        let n = list.iter().rposition(|s| !matches!(s.kind, StmtKind::Empty)).map_or(0, |i| i + 1);
        for (i, s) in list[..n].iter().enumerate() {
            let last = i + 1 == n;
            self.stmt(if last { inner | ctxt & FALLTHROUGH_OK } else { inner }, s);
        }
    }

    /// `defaults` are the positions of the default clauses.
    fn multiple_defaults(&mut self, defaults: impl Iterator<Item = Pos>) {
        let mut first = None;
        for pos in defaults {
            match first {
                Some(f) => self.error(pos, format!("multiple defaults (first at {})", self.pos_string(f))),
                None => first = Some(pos),
            }
        }
    }

    pub fn open_scope(&mut self, pos: Pos) {
        self.env.scope = self.new_scope(self.env.scope, pos, 0);
    }
    pub fn close_scope(&mut self) {
        self.env.scope = self.scope(self.env.scope).parent;
    }

    fn suspended_call(&mut self, keyword: &str, call: E) {
        if !matches!(call.kind, ExprKind::Call { .. }) {
            self.error(call.start(), format!("expression in {keyword} must be function call"));
            self.use_(&[call]);
            return;
        }
        let mut x = Operand::default();
        let msg = match self.raw_expr(None, &mut x, call, Ty::NIL, false) {
            ExprClass::Conversion => "requires function call, not conversion",
            ExprClass::Expression => "discards result of",
            ExprClass::Statement => return,
        };
        self.error(x.pos(), format!("{keyword} {msg} {}", self.os(&x)));
    }

    fn case_values(&mut self, x: &mut Operand, values: &'static [Expr], seen: &mut CaseValues) {
        for e in values {
            let mut v = Operand::default();
            self.expr(None, &mut v, e);
            if !x.is_valid() || !v.is_valid() {
                continue;
            }
            self.convert_untyped(&mut v, x.typ);
            if !v.is_valid() {
                continue;
            }
            // In this order, errors are reported at the case values.
            let mut res = v.clone();
            self.comparison(&mut res, x, BinOp::Eq, true);
            if !res.is_valid() || v.mode != Mode::Constant {
                continue;
            }
            let is_float = self.is_float(v.typ);
            let Some(entry) = v.val.as_ref().and_then(|val| seen.entry(val, is_float)) else { continue };
            if let Some(&(pos, _)) = entry.iter().find(|(_, t)| self.identical(v.typ, *t)) {
                let mut err = ErrorDesc::new();
                err.addf(v.pos(), format!("duplicate case {} in expression switch", self.os(&v)));
                err.addf(pos, "previous case");
                self.report(err);
                continue;
            }
            entry.push((v.pos(), v.typ));
        }
    }

    /// Does `e` denote the predeclared value nil?
    fn is_nil(&self, e: E) -> bool {
        expr_name(unparen(e)).is_some_and(|name| {
            let o = self.lookup(name);
            o.is_some() && matches!(self.obj(o).kind, ObjKind::Nil)
        })
    }

    /// Checks the types of a type switch case. `x` is the switch operand, or
    /// `None` if it is invalid. `seen` has the types of earlier cases, NIL for
    /// nil. Returns the type of the variable declared by the switch.
    fn case_types(&mut self, x: &mut Option<Operand>, types: &'static [Expr], seen: &mut Vec<(Ty, E)>) -> Ty {
        let mut t = Ty::NIL;
        'types: for e in types {
            if self.is_nil(e) {
                t = Ty::NIL;
                self.expr(None, &mut Operand::default(), e); // for the recorded facts
            } else {
                t = self.var_type(e);
                if !self.is_valid(t) {
                    continue;
                }
            }
            for &(u, other) in seen.iter() {
                if t.is_nil() && u.is_nil() || t.is_some() && u.is_some() && self.identical(t, u) {
                    let name = if t.is_nil() { "nil".into() } else { self.ts(t) };
                    let mut err = ErrorDesc::new();
                    err.addf(e.start(), format!("duplicate case {name} in type switch"));
                    err.addf(other.start(), "previous case");
                    self.report(err);
                    continue 'types;
                }
            }
            seen.push((t, e));
            if let (Some(x), true) = (x.as_mut(), t.is_some()) {
                self.type_assertion(e, x, t, true);
            }
        }
        // With exactly one type the variable has that type, otherwise the
        // type of the operand.
        if types.len() != 1 || t.is_nil() {
            t = x.as_ref().map_or(INVALID, |x| x.typ);
        }
        t
    }

    pub fn stmt(&mut self, ctxt: u32, s: &'static Stmt) {
        // Function literals are processed before the scope changes.
        let top = self.delayed.len();
        self.stmt1(ctxt, s);
        self.process_delayed(top);
    }

    /// Checks a block that is part of another statement, e.g. a loop body.
    pub fn block_stmt(&mut self, ctxt: u32, b: &'static Block) {
        let top = self.delayed.len();
        self.open_scope(b.pos);
        self.stmt_list(ctxt & !(FALLTHROUGH_OK | FINAL_SWITCH_CASE | IN_TYPE_SWITCH), &b.stmts);
        self.close_scope();
        self.process_delayed(top);
    }

    fn simple_stmt(&mut self, s: &'static Option<Box<Stmt>>) {
        if let Some(s) = s {
            self.stmt(0, s);
        }
    }

    fn condition(&mut self, cond: E, what: &str) {
        let mut x = Operand::default();
        self.expr(None, &mut x, cond);
        if x.is_valid() && !self.all_boolean(x.typ) {
            self.error(cond.start(), format!("non-boolean condition in {what} statement"));
        }
    }

    fn stmt1(&mut self, ctxt: u32, s: &'static Stmt) {
        let inner = ctxt & !(FALLTHROUGH_OK | FINAL_SWITCH_CASE | IN_TYPE_SWITCH);
        match &s.kind {
            StmtKind::Empty => {}
            StmtKind::Decl(list) => self.decl_stmt(list),
            StmtKind::Labeled(_, s) => {
                self.env.has_label = true;
                self.stmt(ctxt, s);
            }
            StmtKind::Expr(e) => {
                let mut x = Operand::default();
                let kind = self.raw_expr(None, &mut x, e, Ty::NIL, false);
                let msg = match x.mode {
                    Mode::Builtin => "must be called",
                    Mode::TypExpr => "is not an expression",
                    _ if kind == ExprClass::Statement => return,
                    _ => "is not used",
                };
                self.error(x.pos(), format!("{} {msg}", self.os(&x)));
            }
            StmtKind::Send(ch, value) => {
                let (mut c, mut val) = (Operand::default(), Operand::default());
                self.expr(None, &mut c, ch);
                self.generic_expr(&mut val, value, Ty::NIL);
                if !c.is_valid() || !val.is_valid() {
                    return;
                }
                let elem = self.chan_elem(stmt_start(s), &mut c, false);
                if elem.is_some() {
                    self.assignment(&mut val, elem, "send");
                }
            }
            StmtKind::IncDec(lhs, inc) => {
                let mut x = Operand::default();
                self.expr(None, &mut x, lhs);
                if !x.is_valid() {
                    return;
                }
                if !self.all_numeric(x.typ) {
                    let op = if *inc { "++" } else { "--" };
                    let msg = format!("invalid operation: {}{op} (non-numeric type {})", self.es(lhs), self.ts(x.typ));
                    self.error(lhs.start(), msg);
                    return;
                }
                self.assign_var(lhs, None, Some(&mut x), "assignment");
            }
            StmtKind::Assign { op: None, lhs, rhs } => self.assign_vars(&refs(lhs), &refs(rhs)),
            StmtKind::Define { lhs, rhs } => self.short_var_decl(s.pos, &refs(lhs), &refs(rhs)),
            StmtKind::Assign { op: Some(op), lhs, rhs } => {
                // The parser ensures that both sides are single expressions.
                let mut x = Operand::default();
                self.binary(&mut x, None, &lhs[0], &rhs[0], *op);
                self.assign_var(&lhs[0], None, Some(&mut x), "assignment");
            }
            StmtKind::Go(call) => self.suspended_call("go", call),
            StmtKind::Defer(call) => self.suspended_call("defer", call),
            StmtKind::Return(results) => self.return_stmt(s.pos, results),

            // Branches with labels are checked by `labels`.
            StmtKind::Break(Some(_)) | StmtKind::Continue(Some(_)) | StmtKind::Goto(_) => self.env.has_label = true,
            _ if self.conf.ignore_branch_errors
                && matches!(s.kind, StmtKind::Break(_) | StmtKind::Continue(_) | StmtKind::Fallthrough) => {}
            StmtKind::Break(None) => {
                if ctxt & BREAK_OK == 0 {
                    self.error(s.pos, "break not in for, switch, or select statement");
                }
            }
            StmtKind::Continue(None) => {
                if ctxt & CONTINUE_OK == 0 {
                    self.error(s.pos, "continue not in for statement");
                }
            }
            StmtKind::Fallthrough => {
                if ctxt & FALLTHROUGH_OK == 0 {
                    let msg = if ctxt & FINAL_SWITCH_CASE != 0 {
                        "cannot fallthrough final case in switch"
                    } else if ctxt & IN_TYPE_SWITCH != 0 {
                        "cannot fallthrough in type switch"
                    } else {
                        "fallthrough statement out of place"
                    };
                    self.error(s.pos, msg);
                }
            }

            StmtKind::Block(b) => self.block_stmt(inner, b),
            StmtKind::If { init, cond, then, els } => {
                self.open_scope(s.pos);
                self.simple_stmt(init);
                self.condition(cond, "if");
                self.block_stmt(inner, then);
                if let Some(els) = els {
                    self.stmt(inner, els);
                }
                self.close_scope();
            }
            StmtKind::Switch { init, tag, cases } => {
                self.open_scope(s.pos);
                self.simple_stmt(init);
                self.switch_stmt(inner | BREAK_OK, s.pos, tag.as_ref(), cases);
                self.close_scope();
            }
            StmtKind::TypeSwitch { init, bind, x, cases } => {
                self.open_scope(s.pos);
                self.simple_stmt(init);
                self.type_switch_stmt(inner | BREAK_OK | IN_TYPE_SWITCH, bind.as_ref(), x, cases);
                self.close_scope();
            }
            StmtKind::Select(cases) => self.select_stmt(inner | BREAK_OK, cases),
            StmtKind::Range { key, value, extra, define, x, .. } => {
                let inner = inner | BREAK_OK | CONTINUE_OK;
                // The parser rejects more than two variables.
                self.range_stmt(inner, s, s.pos, key.as_ref(), value.as_ref(), extra.as_ref(), x, *define);
            }
            StmtKind::For { init, cond, post, body } => {
                self.open_scope(s.pos);
                self.simple_stmt(init);
                if let Some(cond) = cond {
                    self.condition(cond, "for");
                }
                self.simple_stmt(post);
                // The parser has rejected this; avoid "declared and not used".
                if let Some(Stmt { kind: StmtKind::Define { lhs, .. }, .. }) = post.as_deref() {
                    self.use_lhs(&refs(lhs));
                    self.use_(&refs(lhs));
                }
                self.block_stmt(inner | BREAK_OK | CONTINUE_OK, body);
                self.close_scope();
            }
        }
    }

    fn return_stmt(&mut self, pos: Pos, results: &'static [Expr]) {
        let res = self.sig(self.env.sig).results.clone();
        let named = res.first().is_some_and(|r| !self.obj(*r).name.is_empty());
        if !results.is_empty() || !named {
            self.init_vars(&res, &refs(results), Some(pos));
            return;
        }
        // Named results are returned implicitly, and must not be shadowed.
        for &obj in res.iter() {
            let alt = self.lookup(&self.name(obj));
            if alt.is_some() && alt != obj {
                let mut err = ErrorDesc::new();
                err.addf(pos, format!("result parameter {} not in scope at return", self.obj(obj).name));
                err.addf(self.obj(alt).pos, format!("inner declaration of {}", self.object_string(obj)));
                self.report(err);
            }
        }
    }

    fn select_stmt(&mut self, inner: u32, cases: &'static [CommClause]) {
        self.multiple_defaults(cases.iter().filter(|c| c.comm.is_none()).map(|c| c.pos));
        for clause in cases {
            if let Some(comm) = &clause.comm {
                // A send, or a receive that is possibly assigned.
                let rhs = match &comm.kind {
                    StmtKind::Assign { rhs, .. } | StmtKind::Define { rhs, .. } if rhs.len() == 1 => Some(&rhs[0]),
                    StmtKind::Expr(x) => Some(x),
                    _ => None,
                };
                let valid = matches!(comm.kind, StmtKind::Send(..))
                    || rhs.is_some_and(|x| matches!(unparen(x).kind, ExprKind::Unary(UnOp::Recv, _)));
                if !valid {
                    self.error(stmt_start(comm), "select case must be send or receive (possibly with assignment)");
                    continue;
                }
            }
            self.open_scope(clause.pos);
            if let Some(comm) = &clause.comm {
                self.stmt(inner, comm);
            }
            self.stmt_list(inner, &clause.body);
            self.close_scope();
        }
    }

    fn switch_stmt(&mut self, inner: u32, pos: Pos, tag: Option<E>, cases: &'static [CaseClause]) {
        let mut x = Operand::default();
        if let Some(tag) = tag {
            self.expr(None, &mut x, tag);
            // An assignment to an invisible variable gives all the relevant checks.
            self.assignment(&mut x, Ty::NIL, "switch expression");
            if x.is_valid() && !self.comparable(x.typ) && !self.has_nil(x.typ) {
                self.error(x.pos(), format!("cannot switch on {} ({} is not comparable)", self.os(&x), self.ts(x.typ)));
                x.invalidate();
            }
        } else {
            // A missing switch expression means true.
            x.mode = Mode::Constant;
            x.typ = BasicKind::Bool.ty();
            x.val = Some(Const::Bool(true));
            x.expr = Some(synthetic_expr(cases.first().map_or(pos, |c| c.pos), ExprKind::Ident("true".into())));
        }

        self.multiple_defaults(cases.iter().filter(|c| c.exprs.is_none()).map(|c| c.pos));
        let mut seen = CaseValues::default();
        for (i, clause) in cases.iter().enumerate() {
            let last = i + 1 == cases.len();
            self.case_values(&mut x, clause.exprs.as_deref().unwrap_or(&[]), &mut seen);
            self.open_scope(clause.pos);
            self.stmt_list(inner | if last { FINAL_SWITCH_CASE } else { FALLTHROUGH_OK }, &clause.body);
            self.close_scope();
        }
    }

    fn type_switch_stmt(&mut self, inner: u32, bind: Option<&'static Ident>, e: E, cases: &'static [CaseClause]) {
        let mut lhs = bind;
        if let Some(id) = bind {
            if id.name == "_" {
                self.soft_error(id.pos, "no new variable on left side of :=");
                lhs = None; // avoid an error about an unused variable
            } else {
                self.record_def(id, ObjId::NIL); // each clause declares its own variable
            }
        }

        let mut x = Operand::default();
        self.expr(None, &mut x, e);
        let mut sx = None; // the operand, if valid
        if x.is_valid() {
            if self.is_type_param(x.typ) {
                self.error(x.pos(), format!("cannot use type switch on type parameter value {}", self.os(&x)));
            } else if self.is_interface(x.typ) {
                sx = Some(x);
            } else {
                self.error(x.pos(), format!("{} is not an interface", self.os(&x)));
            }
        }

        self.multiple_defaults(cases.iter().filter(|c| c.exprs.is_none()).map(|c| c.pos));
        let mut lhs_vars = vec![];
        let mut seen = vec![];
        for clause in cases {
            let t = self.case_types(&mut sx, clause.exprs.as_deref().unwrap_or(&[]), &mut seen);
            self.open_scope(clause.pos);
            if let Some(id) = lhs {
                let obj = self.new_var(VarKind::LocalVar, id.pos, self.pkg, &id.name, t);
                self.declare(self.env.scope, None, obj, clause.pos);
                self.record_implicit(clause.pos, obj);
                lhs_vars.push(obj);
            }
            self.stmt_list(inner, &clause.body);
            self.close_scope();
        }

        // The variables count as one: one use is enough.
        if let Some(id) = lhs {
            let used = lhs_vars.iter().any(|v| self.used_vars.contains(v));
            self.used_vars.extend(lhs_vars); // avoid errors from `usage`
            if !used {
                self.soft_error(id.pos, format!("{} declared and not used", id.name));
            }
        }
    }
}
