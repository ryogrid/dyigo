//! Port of types2/assignments.go: initialization and assignment checks.

use crate::check::{expr_name, unparen};
use crate::errors::ErrorDesc;
use crate::expr::ConvError;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use dyigo_syntax::hash::HashSet;

/// "1 value", "2 values"
pub fn measure(x: usize, unit: &str) -> String {
    format!("{x} {unit}{}", if x == 1 { "" } else { "s" })
}

pub fn operand_types(list: &[Operand]) -> Vec<Ty> {
    list.iter().map(|x| x.typ).collect()
}

fn is_call(e: E) -> bool {
    matches!(unparen(e).kind, ExprKind::Call { .. })
}

impl Checker {
    /// Checks that `x` can be assigned to a variable of type `t` (NIL for the
    /// blank identifier), converting untyped values. `x` is invalidated if not.
    pub fn assignment(&mut self, x: &mut Operand, t: Ty, context: &str) {
        self.single_value(x);
        match x.mode {
            Mode::Invalid => return, // reported before
            Mode::NilValue | Mode::Constant | Mode::Variable | Mode::MapIndex | Mode::Value | Mode::CommaOk | Mode::CommaErr => {}
            _ => {
                self.error(x.pos(), format!("cannot assign {} to {} in {context}", self.os(x), self.type_or_nil(t)));
                x.invalidate();
                return;
            }
        }

        if self.is_untyped(x.typ) {
            // Constants assigned to interfaces or _ get their default type.
            let mut target = t;
            if self.operand_is_nil(x) {
                if t.is_nil() {
                    self.error(x.pos(), format!("use of untyped nil in {context}"));
                    x.invalidate();
                    return;
                }
            } else if t.is_nil() || self.is_non_type_param_interface(t) {
                target = self.default_type(x.typ);
            }
            let (new_type, val) = match self.implicit_type_and_value(x, target) {
                Ok(r) => r,
                Err(code) => {
                    let why = match code {
                        ConvError::Truncated => " (truncated)",
                        ConvError::Overflow => " (overflows)",
                        ConvError::Other => "",
                    };
                    let msg = format!("cannot use {} as {} value in {context}{why}", self.os(x), self.type_or_nil(target));
                    self.error(x.pos(), msg);
                    x.invalidate();
                    return;
                }
            };
            if let Some(val) = val {
                if let Some(e) = x.expr {
                    self.update_expr_val(e, &val);
                }
                x.val = Some(val);
            }
            if new_type != x.typ {
                x.typ = new_type;
                if let Some(e) = x.expr {
                    self.update_expr_type(e, new_type, false);
                }
            }
        }

        // A generic function value must be instantiated.
        let target = self.new_target(t, context);
        self.non_generic(target.as_ref(), x);
        if !x.is_valid() || t.is_nil() {
            return;
        }

        let mut cause = String::new();
        if !self.assignable_to(x, t, &mut cause) {
            let sep = if cause.is_empty() { "" } else { ": " };
            self.error(x.pos(), format!("cannot use {} as {} value in {context}{sep}{cause}", self.os(x), self.ts(t)));
            x.invalidate();
        }
    }

    fn type_or_nil(&self, t: Ty) -> String {
        if t.is_nil() { "<nil>".into() } else { self.ts(t) }
    }

    /// Gives an object without type the invalid type.
    fn ensure_type(&mut self, o: ObjId) {
        if self.obj_type(o).is_nil() {
            self.obj_mut(o).typ = INVALID;
        }
    }

    /// Is either the operand or the type of `lhs` known to be invalid?
    fn invalid_init(&mut self, lhs: ObjId, x: &Operand) -> bool {
        let t = self.obj_type(lhs);
        !x.is_valid() || !self.is_valid(x.typ) || t.is_some() && !self.is_valid(t)
    }

    pub fn init_const(&mut self, lhs: ObjId, x: &mut Operand) {
        if self.invalid_init(lhs, x) {
            self.ensure_type(lhs);
            return;
        }
        if x.mode != Mode::Constant {
            self.error(x.pos(), format!("{} is not constant", self.os(x)));
            self.ensure_type(lhs);
            return;
        }
        if self.obj_type(lhs).is_nil() {
            self.obj_mut(lhs).typ = x.typ;
        }
        self.assignment(x, self.obj_type(lhs), "constant declaration");
        if x.is_valid() {
            if let ObjKind::Const { val } = &mut self.obj_mut(lhs).kind {
                *val = x.val.clone();
            }
        }
    }

    /// Checks the initialization `lhs = x`. If `lhs` has no type yet it gets
    /// that of `x`, or the invalid type after an error, which also invalidates `x`.
    pub fn init_var(&mut self, lhs: ObjId, x: &mut Operand, context: &str) {
        if self.invalid_init(lhs, x) {
            self.ensure_type(lhs);
            x.invalidate();
            return;
        }
        if self.obj_type(lhs).is_nil() {
            let mut typ = x.typ;
            if self.is_untyped(typ) {
                if typ == BasicKind::UntypedNil.ty() {
                    self.error(x.pos(), format!("use of untyped nil in {context}"));
                    self.obj_mut(lhs).typ = INVALID;
                    x.invalidate();
                    return;
                }
                typ = self.default_type(typ);
            }
            self.obj_mut(lhs).typ = typ;
        }
        self.assignment(x, self.obj_type(lhs), context);
    }

    /// The variable of this package denoted by the name, and whether it was used
    /// so far. For left sides, which are evaluated but do not count as uses.
    pub(crate) fn lhs_use(&self, name: &str) -> Option<(ObjId, bool)> {
        let v = self.lookup(name);
        (v.is_some() && self.is_var(v) && self.obj(v).pkg == self.pkg).then(|| (v, self.used_vars.contains(&v)))
    }
    pub(crate) fn restore_use(&mut self, v: Option<(ObjId, bool)>) {
        if let Some((v, false)) = v {
            self.used_vars.remove(&v);
        }
    }

    /// The type of the left side of an assignment: NIL for the blank
    /// identifier, or the invalid type.
    fn lhs_var(&mut self, lhs: E) -> Ty {
        let ident = unparen(lhs);
        let name = expr_name(ident);
        if name == Some("_") {
            self.record_def_at(ident.pos, ObjId::NIL);
            return Ty::NIL;
        }
        let v = name.and_then(|n| self.lhs_use(n));
        let mut x = Operand::default();
        self.expr(None, &mut x, lhs);
        self.restore_use(v);
        if !x.is_valid() || !self.is_valid(x.typ) {
            return INVALID;
        }

        // It must be addressable or a map index expression.
        if matches!(x.mode, Mode::Variable | Mode::MapIndex) {
            return x.typ;
        }
        let e = x.expr.unwrap_or(lhs);
        if let ExprKind::Selector(base, _) = &e.kind {
            let mut op = Operand::default();
            self.expr(None, &mut op, base);
            if op.mode == Mode::MapIndex {
                self.error(x.pos(), format!("cannot assign to struct field {} in map", self.es(e)));
                return INVALID;
            }
        }
        self.error(x.pos(), format!("cannot assign to {} (neither addressable nor a map index expression)", self.es(e)));
        INVALID
    }

    /// Checks the assignment `lhs = x` or, without `x`, `lhs = rhs`. If `x` is
    /// given it is the value of `rhs`, and is invalidated after an error.
    pub fn assign_var(&mut self, lhs: E, rhs: Option<E>, x: Option<&mut Operand>, context: &str) {
        let t = self.lhs_var(lhs); // NIL for _
        if t.is_some() && !self.is_valid(t) {
            if let Some(x) = x {
                x.invalidate();
            } else if let Some(rhs) = rhs {
                self.use_(&[rhs]);
            }
            return;
        }
        let mut value = Operand::default();
        let x = match (x, rhs) {
            (Some(x), _) => x,
            (None, Some(rhs)) => {
                let u = if t.is_some() { self.underlying(t) } else { Ty::NIL };
                let target = match self.ty(u) {
                    Type::Signature(_) => self.new_target(t, &self.es(lhs)),
                    _ => None,
                };
                self.expr(target.as_ref(), &mut value, rhs);
                &mut value
            }
            (None, None) => unreachable!("assignment without value"),
        };
        let blank = t.is_nil() && context == "assignment";
        self.assignment(x, t, if blank { "assignment to _ identifier" } else { context });
    }

    pub fn var_types(&self, list: &[ObjId]) -> Vec<Ty> {
        list.iter().map(|v| self.obj_type(*v)).collect()
    }

    /// The types as `(t1, t2, ...)`. If `variadic`, the last one is written
    /// `...E`, where E is its element type; if `has_dots`, it is written `T...`.
    pub fn types_summary(&mut self, list: &[Ty], variadic: bool, has_dots: bool) -> String {
        let mut res = vec![];
        for (i, &t) in list.iter().enumerate() {
            let mut s = if t.is_nil() || !self.is_valid(t) {
                "unknown type".to_string()
            } else if self.is_untyped(t) {
                // "number" does not suggest that a specific type is required.
                if self.is_numeric(t) { "number".into() } else { self.ts(t).replace("untyped ", "") }
            } else {
                self.ts(t)
            };
            if i == list.len() - 1 {
                if variadic {
                    if let Type::Slice(elem) = self.ty(t) {
                        s = self.ts(*elem);
                    }
                    s = format!("...{s}");
                } else if has_dots {
                    s.push_str("...");
                }
            }
            res.push(s);
        }
        format!("({})", res.join(", "))
    }

    fn assign_error(&mut self, rhs: &[E], l: usize, r: usize) {
        let (vars, vals) = (measure(l, "variable"), measure(r, "value"));
        let rhs0 = rhs[0];
        let msg = match &unparen(rhs0).kind {
            ExprKind::Call { fun, .. } if rhs.len() == 1 => {
                format!("assignment mismatch: {vars} but {} returns {vals}", self.es(fun))
            }
            _ => format!("assignment mismatch: {vars} but {vals}"),
        };
        self.error(rhs0.start(), msg);
    }

    fn return_error(&mut self, mut at: Pos, lhs: &[ObjId], rhs: &[Operand]) {
        let (l, r) = (lhs.len(), rhs.len());
        let mut qualifier = "not enough";
        if r > l {
            at = rhs[l].pos(); // first extra value
            qualifier = "too many";
        } else if r > 0 {
            at = rhs[r - 1].pos(); // last value
        }
        let mut err = ErrorDesc::new();
        err.addf(at, format!("{qualifier} return values"));
        err.addf(0, format!("have {}", self.types_summary(&operand_types(rhs), false, false)));
        err.addf(0, format!("want {}", self.types_summary(&self.var_types(lhs), false, false)));
        self.report(err);
    }

    /// Checks the initialization of `lhs` with `orig_rhs`. In a return statement,
    /// whose position is `return_pos`, `lhs` are the result parameters.
    pub fn init_vars(&mut self, lhs: &[ObjId], orig_rhs: &[E], return_pos: Option<Pos>) {
        let (l, r) = (lhs.len(), orig_rhs.len());
        let context = match return_pos {
            Some(_) => "return statement",
            None if l > 1 => "multiple assignment",
            None => "assignment",
        };

        // A single call is handled below, for a better error message.
        if l == r && !(r == 1 && is_call(orig_rhs[0])) {
            for (&v, &e) in lhs.iter().zip(orig_rhs) {
                let mut desc = self.name(v);
                if return_pos.is_some() && desc.is_empty() {
                    desc = "result variable".into();
                }
                let target = self.new_target(self.obj_type(v), &desc);
                let mut x = Operand::default();
                self.expr(target.as_ref(), &mut x, e);
                self.init_var(v, &mut x, context);
            }
            return;
        }

        // Otherwise there must be one expression with several values. A
        // mismatch is only reported if there are no errors on the right.
        if r != 1 {
            if self.use_(orig_rhs) {
                if let Some(at) = return_pos {
                    let rhs = self.expr_list(orig_rhs);
                    self.return_error(at, lhs, &rhs);
                } else {
                    self.assign_error(orig_rhs, l, r);
                }
            }
            lhs.iter().for_each(|&v| self.ensure_type(v));
            return;
        }

        let (mut rhs, comma_ok) = self.multi_expr(orig_rhs[0], l == 2 && return_pos.is_none());
        if l == rhs.len() {
            for (&v, x) in lhs.iter().zip(&mut rhs) {
                self.init_var(v, x, context);
            }
            // Only if both succeeded (go.dev/issue/59371).
            if comma_ok && rhs.iter().all(Operand::is_valid) {
                self.record_comma_ok_types(orig_rhs[0], &mut rhs);
            }
            return;
        }
        if rhs[0].is_valid() {
            if let Some(at) = return_pos {
                self.return_error(at, lhs, &rhs);
            } else {
                self.assign_error(orig_rhs, l, rhs.len());
            }
        }
        lhs.iter().for_each(|&v| self.ensure_type(v));
    }

    /// Checks the assignment of `orig_rhs` to `lhs`, like `init_vars`.
    pub fn assign_vars(&mut self, lhs: &[E], orig_rhs: &[E]) {
        let (l, r) = (lhs.len(), orig_rhs.len());
        let context = if l > 1 { "multiple assignment" } else { "assignment" };

        if l == r && !(r == 1 && is_call(orig_rhs[0])) {
            for (&lhs, &rhs) in lhs.iter().zip(orig_rhs) {
                self.assign_var(lhs, Some(rhs), None, context);
            }
            return;
        }
        if r != 1 {
            let ok_lhs = self.use_lhs(lhs);
            let ok_rhs = self.use_(orig_rhs);
            if ok_lhs && ok_rhs {
                self.assign_error(orig_rhs, l, r);
            }
            return;
        }

        let (mut rhs, comma_ok) = self.multi_expr(orig_rhs[0], l == 2);
        if l == rhs.len() {
            for (&lhs, x) in lhs.iter().zip(&mut rhs) {
                self.assign_var(lhs, None, Some(x), context);
            }
            if comma_ok && rhs.iter().all(Operand::is_valid) {
                self.record_comma_ok_types(orig_rhs[0], &mut rhs);
            }
            return;
        }
        if rhs[0].is_valid() {
            self.assign_error(orig_rhs, l, rhs.len());
        }
        self.use_lhs(lhs);
    }

    pub fn short_var_decl(&mut self, pos: Pos, lhs: &[E], rhs: &[E]) {
        let top = self.delayed.len();
        let scope = self.env.scope;

        let mut seen = HashSet::default();
        let mut lhs_vars = vec![];
        let mut new_vars = vec![];
        let mut has_err = false;
        for &e in lhs {
            // Takes the place of invalid left sides.
            let mut var = ObjId::NIL;
            if let Some(name) = expr_name(e) {
                // The scope of new variables starts after the declaration, so
                // this finds only variables that are redeclared.
                let alt = self.scope_lookup(scope, name);
                if name != "_" && !seen.insert(name) {
                    self.error(e.pos, format!("{name} repeated on left side of :="));
                    has_err = true;
                } else if alt.is_some() {
                    self.record_use_at(e.pos, alt);
                    if self.is_var(alt) {
                        var = alt;
                    } else {
                        self.error(e.pos, format!("cannot assign to {name}"));
                        has_err = true;
                    }
                } else {
                    var = self.new_var(VarKind::LocalVar, e.pos, self.pkg, name, Ty::NIL);
                    if name != "_" {
                        new_vars.push(var);
                    }
                    self.record_def_at(e.pos, var);
                }
            } else {
                self.use_lhs(&[e]);
                self.error(e.start(), format!("non-name {} on left side of :=", self.es(e)));
                has_err = true;
            }
            lhs_vars.push(var);
        }
        for (v, e) in lhs_vars.iter_mut().zip(lhs) {
            if v.is_nil() {
                *v = self.new_var(VarKind::LocalVar, e.pos, self.pkg, "_", Ty::NIL);
            }
        }

        self.init_vars(&lhs_vars, rhs, None);
        // Function literals on the right do not see the new variables.
        self.process_delayed(top);

        if new_vars.is_empty() && !has_err {
            self.soft_error(pos, "no new variables on left side of :=");
            return;
        }
        let scope_pos = rhs.last().map_or(pos, |e| e.end);
        for v in new_vars {
            self.declare(scope, None, v, scope_pos); // the definition is recorded already
        }
    }
}
