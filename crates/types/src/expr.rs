//! Expression checking.

use crate::check::*;
use crate::constant::{self, Const};
use crate::types::*;
use dyigo_syntax::{ast::*, parser::unparen, Pos};
use num_bigint::BigInt;

impl Checker {
    fn record(&mut self, e: &Expr, tv: &TV) {
        self.info.tv.insert(e.id, tv.clone());
    }
    fn value(&self, ty: Ty) -> TV {
        TV { mode: Mode::Value, ty, val: None }
    }
    fn n(&self, t: Ty) -> String {
        self.info.types.name(t)
    }

    pub(crate) fn describe(&self, e: &Expr, op: &TV) -> String {
        let t = text(e);
        let ty = self.n(op.ty);
        match op.mode {
            Mode::Const => {
                let v = match op.val.as_ref().unwrap() {
                    Const::Int(i) if i.to_string() != t => format!(" {i}"),
                    Const::Float(f) if f.is_integer() && f.to_integer().to_string() != t => format!(" {}", f.to_integer()),
                    _ => String::new(),
                };
                if self.info.types.is_untyped(op.ty) { format!("{t} ({ty} constant{v})") } else { format!("{t} (constant{v} of type {ty})") }
            }
            Mode::Nil => "untyped nil".into(),
            Mode::Var => format!("{t} (variable of type {ty})"),
            Mode::MapIndex => format!("{t} (map index expression of type {ty})"),
            Mode::Type => format!("{t} (type)"),
            Mode::NoValue => format!("{t} (no value)"),
            Mode::Builtin(_) => format!("{t} (built-in)"),
            _ => format!("{t} (value of type {ty})"),
        }
    }

    /// Checks an expression that must be a single value.
    pub(crate) fn expr(&mut self, e: &Expr) -> R<TV> {
        self.expr_hint(e, None)
    }
    pub(crate) fn expr_hint(&mut self, e: &Expr, hint: Option<Ty>) -> R<TV> {
        let op = self.raw(e, hint)?;
        match op.mode {
            Mode::NoValue => err(e.pos, format!("{} (no value) used as value", text(e))),
            Mode::Type => err(e.pos, format!("{} (type) is not an expression", text(e))),
            Mode::Builtin(_) => err(e.pos, format!("{} (built-in) must be called", text(e))),
            _ => match self.info.types.kind(op.ty) {
                Kind::Tuple(_) => err(e.pos, format!("multiple-value {} (value of type {}) in single-value context", text(e), self.n(op.ty))),
                _ => Ok(op),
            },
        }
    }

    /// Result types of an expression used where `want` values are expected.
    /// With `want` == 2 the comma-ok forms yield two.
    pub(crate) fn expr_multi(&mut self, e: &Expr, want: usize) -> R<Vec<Ty>> {
        let op = self.raw(e, None)?;
        if let Kind::Tuple(v) = self.info.types.kind(op.ty).clone() {
            if op.mode == Mode::NoValue {
                return err(e.pos, format!("{} (no value) used as value", text(e)));
            }
            return Ok(v);
        }
        if want == 2 && matches!(op.mode, Mode::MapIndex | Mode::CommaOk) {
            return Ok(vec![op.ty, Basic::UntypedBool.ty()]);
        }
        if matches!(op.mode, Mode::Type | Mode::Builtin(_)) {
            return err(e.pos, format!("{} is not an expression", self.describe(e, &op)));
        }
        Ok(vec![op.ty])
    }

    pub(crate) fn raw(&mut self, e: &Expr, hint: Option<Ty>) -> R<TV> {
        let tv = self.raw0(e, hint)?;
        if let (Mode::Const, Some(b)) = (tv.mode, self.info.types.basic(tv.ty)) {
            if let Some(Const::Int(i)) = &tv.val {
                if self.info.types.is_untyped(tv.ty) && i.bits() > 512 {
                    return err(e.pos, format!("constant {} overflow", match &unparen(e).kind {
                        ExprKind::Binary(BinOp::Shl, ..) => "shift",
                        ExprKind::Binary(BinOp::Mul, ..) => "multiplication",
                        ExprKind::Binary(BinOp::Add, ..) => "addition",
                        _ => "expression",
                    }));
                }
            }
            let _ = b;
        }
        self.record(e, &tv);
        Ok(tv)
    }

    fn raw0(&mut self, e: &Expr, hint: Option<Ty>) -> R<TV> {
        let cv = |t: Basic, v| Ok(TV { mode: Mode::Const, ty: t.ty(), val: Some(v) });
        match &e.kind {
            ExprKind::Int(s) => cv(Basic::UntypedInt, Const::parse_int(s)),
            ExprKind::Float(s) => match Const::parse_float(s) {
                Some(c) => cv(Basic::UntypedFloat, c),
                None => err(e.pos, format!("unsupported: float literal {s}")),
            },
            ExprKind::Imag(_) => unsupported(e.pos, "complex numbers"),
            ExprKind::Char(c) => cv(Basic::UntypedRune, Const::int(*c as i64)),
            ExprKind::Str(s) => cv(Basic::UntypedString, Const::Str(s.clone())),
            ExprKind::Paren(x) => self.raw(x, hint),
            ExprKind::Ident(n) => self.ident(e, n),
            ExprKind::FuncLit { sig, body } => {
                let t = self.sig(sig)?;
                self.func_body(None, sig, t, body, e.pos)?;
                Ok(self.value(t))
            }
            ExprKind::CompositeLit { ty, elems } => self.composite(e, ty.as_deref(), elems, hint),
            ExprKind::Selector(x, s) => self.selector(e, x, s),
            ExprKind::Index(x, i) => self.index(e, x, i),
            ExprKind::Slice(x, parts) => self.slice_expr(e, x, parts),
            ExprKind::TypeAssert(x, t) => {
                let op = self.expr(x)?;
                let Some(t) = t else { return err(e.pos, "invalid syntax tree: use of .(type) outside type switch") };
                if !self.info.types.is_interface(op.ty) {
                    return err(x.pos, format!("invalid operation: {} is not an interface", text(x)));
                }
                let tt = self.ty(t)?;
                self.check_impossible(x, op.ty, tt, t.pos)?;
                Ok(TV { mode: Mode::CommaOk, ty: tt, val: None })
            }
            ExprKind::Call { fun, args, spread } => self.call(e, fun, args, *spread),
            ExprKind::Star(x) => {
                if let Some(t) = self.try_ty(e)? {
                    return Ok(TV { mode: Mode::Type, ty: t, val: None });
                }
                let op = self.expr(x)?;
                if op.mode == Mode::Nil {
                    return err(e.pos, "invalid operation: cannot indirect nil");
                }
                match self.info.types.elem_of_ptr(op.ty) {
                    Some(t) => Ok(TV { mode: Mode::Var, ty: t, val: None }),
                    None => err(e.pos, format!("invalid operation: cannot indirect {}", self.describe(x, &op))),
                }
            }
            ExprKind::Unary(op, x) => self.unary(e, *op, x, hint),
            ExprKind::Binary(op, x, y) => self.binary(e, *op, x, y),
            _ => {
                let t = self.ty(e)?;
                Ok(TV { mode: Mode::Type, ty: t, val: None })
            }
        }
    }

    pub(crate) fn check_impossible(&mut self, x: &Expr, iface: Ty, t: Ty, pos: Pos) -> R<()> {
        if !self.info.types.is_interface(t) {
            if let Some(why) = self.info.missing_method(t, iface) {
                return err(pos, format!("impossible type assertion: {}.({})\n\t{} does not implement {} {why}", text(x), self.n(t), self.n(t), self.n(iface)));
            }
        }
        Ok(())
    }

    fn ident(&mut self, e: &Expr, n: &str) -> R<TV> {
        if n == "_" {
            return err(e.pos, "cannot use _ as value");
        }
        let o = self.lookup(n, e.pos)?;
        self.info.uses.insert(e.id, o);
        let level = self.func.len() as u32;
        let obj = &mut self.info.objs[o as usize];
        let ty = obj.ty;
        Ok(match &mut obj.kind {
            ObjKind::Const(v) => {
                let mut v = v.clone();
                if n == "iota" && obj.pos == 0 {
                    match self.iota {
                        Some(i) => v = Const::int(i as i64),
                        None => return err(e.pos, "cannot use iota outside constant declaration"),
                    }
                }
                TV { mode: Mode::Const, ty, val: Some(v) }
            }
            ObjKind::Type => TV { mode: Mode::Type, ty, val: None },
            ObjKind::Var { global, func, escapes, used } => {
                *used = true;
                if *global {
                    self.deps.insert(o);
                } else if *func != level {
                    *escapes = true;
                }
                TV { mode: Mode::Var, ty, val: None }
            }
            ObjKind::Func(i) => {
                self.deps.insert(o);
                let mut ty = ty;
                if ty == INVALID {
                    let d = self.info.funcs[*i as usize].decl.clone();
                    ty = self.sig(&d.sig)?;
                    self.info.objs[o as usize].ty = ty;
                }
                self.value(ty)
            }
            ObjKind::Builtin(b) => TV { mode: Mode::Builtin(*b), ty: INVALID, val: None },
            ObjKind::Nil => TV { mode: Mode::Nil, ty, val: None },
        })
    }

    // ---- conversion of untyped operands and assignability

    /// Gives an untyped expression its final type, recursively.
    fn set_type(&mut self, e: &Expr, t: Ty) {
        let Some(tv) = self.info.tv.get(&e.id) else { return };
        if !self.info.types.is_untyped(tv.ty) {
            return;
        }
        let val = match (&tv.val, self.info.types.basic(t)) {
            (Some(v), Some(b)) => Some(v.represent(b).unwrap_or_else(|| v.clone())),
            (v, _) => v.clone(),
        };
        let mode = tv.mode;
        self.info.tv.insert(e.id, TV { mode, ty: t, val });
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::Unary(_, x) => self.set_type(x, t),
            ExprKind::Binary(op, x, y) if !op.is_comparison() => {
                self.set_type(x, t);
                if !op.is_shift() {
                    self.set_type(y, t);
                }
            }
            _ => {}
        }
    }

    /// Converts an untyped operand to `t`. Typed operands are left alone.
    pub(crate) fn convert_untyped(&mut self, op: &mut TV, e: &Expr, t: Ty) -> R<()> {
        let types = &self.info.types;
        if !types.is_untyped(op.ty) || t == INVALID {
            return Ok(());
        }
        let mismatch = |c: &Checker| err(e.pos, format!("cannot use {} as {} value", c.describe(e, op), c.n(t)));
        if op.mode == Mode::Nil {
            if !types.has_nil(t) {
                return mismatch(self);
            }
            self.info.tv.insert(e.id, TV { mode: Mode::Nil, ty: t, val: None });
            op.ty = t;
            let mut x = e;
            while let ExprKind::Paren(p) = &x.kind {
                x = p;
                self.info.tv.insert(x.id, op.clone());
            }
            return Ok(());
        }
        if types.is_interface(t) {
            if self.info.missing_method(types.default_type(op.ty), t).is_some() {
                return mismatch(self);
            }
            let d = types.default_type(op.ty);
            return self.convert_untyped(op, e, d);
        }
        let Some(b) = types.basic(t) else { return mismatch(self) };
        if types.is_untyped(t) {
            // Both untyped: numeric kinds combine, others must match.
            if op.ty != t && !(types.is_numeric(op.ty) && types.is_numeric(t)) {
                return mismatch(self);
            }
            if let Some(v) = &op.val {
                op.val = Some(v.represent(b).unwrap_or_else(|| v.clone()));
            }
            op.ty = t;
            return Ok(());
        }
        if let Some(v) = &op.val {
            match v.represent(b) {
                Some(v) => op.val = Some(v),
                None if types.is_numeric(op.ty) && types.is_numeric(t) => {
                    let what = if types.is_integer(t) && v.to_int().is_none() { "truncated" } else { "overflows" };
                    let name = self.n(t);
                    let d = self.describe(e, op);
                    return err(e.pos, match what {
                        "truncated" => format!("cannot use {d} as {name} value ({what})"),
                        _ => format!("cannot use {d} as {name} value ({what}) or constant overflows {name}"),
                    });
                }
                None => return mismatch(self),
            }
        } else {
            let ok = (types.is_bool(op.ty) && types.is_bool(t)) || (types.is_numeric(op.ty) && types.is_numeric(t))
                || (types.is_string(op.ty) && types.is_string(t));
            if !ok {
                return mismatch(self);
            }
            if let Some((sx, _)) = untyped_shift(&self.info, e) {
                if !types.is_integer(t) {
                    let msg = format!("invalid operation: shifted operand {} (type {}) must be integer", text(sx), self.n(t));
                    return err(sx.pos, msg);
                }
            }
        }
        op.ty = t;
        self.set_type(e, t);
        Ok(())
    }

    pub(crate) fn assignable(&self, v: Ty, t: Ty) -> Result<(), String> {
        let types = &self.info.types;
        if v == t {
            return Ok(());
        }
        let (vu, tu) = (types.under(v), types.under(t));
        let named = |t: Ty| matches!(types.kind(t), Kind::Named(_) | Kind::Basic(_));
        if vu == tu && (!named(v) || !named(t)) {
            return Ok(());
        }
        if types.is_interface(t) {
            return match self.info.missing_method(v, t) {
                None => Ok(()),
                Some(why) => Err(format!(":\n\t{} does not implement {} {why}", self.n(v), self.n(t))),
            };
        }
        if let (Kind::Chan(ChanDir::Both, a), Kind::Chan(_, b)) = (types.kind(vu), types.kind(tu)) {
            if a == b && (!named(v) || !named(t)) {
                return Ok(());
            }
        }
        Err(String::new())
    }

    pub(crate) fn check_assignable(&mut self, v: Ty, t: Ty, pos: Pos, ctx: &str) -> R<()> {
        if v == Basic::UntypedBool.ty() && self.info.types.is_bool(t) || (v == Basic::UntypedBool.ty() && t == ANY) {
            return Ok(());
        }
        match self.assignable(v, t) {
            Ok(()) => Ok(()),
            Err(why) => err(pos, format!("cannot use value of type {} as {} value in {ctx}{why}", self.n(v), self.n(t))),
        }
    }

    /// Checks that `op` can be assigned to `t` and finalises its type.
    pub(crate) fn assign(&mut self, op: &mut TV, e: &Expr, t: Ty, ctx: &str) -> R<()> {
        if self.info.types.is_untyped(op.ty) {
            return self.convert_untyped(op, e, t).map_err(|mut er| {
                if er.msg.starts_with("cannot use") && er.msg.ends_with("value") {
                    er.msg = format!("{} in {ctx}", er.msg);
                }
                er
            });
        }
        match self.assignable(op.ty, t) {
            Ok(()) => Ok(()),
            Err(why) => err(e.pos, format!("cannot use {} as {} value in {ctx}{why}", self.describe(e, op), self.n(t))),
        }
    }
    pub(crate) fn assign_expr(&mut self, e: &Expr, t: Ty, ctx: &str) -> R<()> {
        let mut op = self.expr_hint(e, Some(t))?;
        self.assign(&mut op, e, t, ctx)
    }
    /// Checks an expression and gives untyped results their default type.
    pub(crate) fn default_expr(&mut self, e: &Expr) -> R<TV> {
        let mut op = self.expr(e)?;
        if op.mode == Mode::Nil {
            return err(e.pos, "use of untyped nil");
        }
        let t = self.info.types.default_type(op.ty);
        self.convert_untyped(&mut op, e, t)?;
        Ok(op)
    }

    // ---- operators

    fn unary(&mut self, e: &Expr, op: UnOp, x: &Expr, hint: Option<Ty>) -> R<TV> {
        if op == UnOp::Addr {
            let inner = unparen(x);
            if matches!(inner.kind, ExprKind::CompositeLit { .. }) {
                let h = hint.and_then(|h| self.info.types.elem_of_ptr(h));
                let v = self.expr_hint(x, h)?;
                let t = self.info.types.ptr(v.ty);
                return Ok(self.value(t));
            }
            let v = self.expr(x)?;
            if v.mode != Mode::Var {
                return err(e.pos, format!("invalid operation: cannot take address of {}", self.describe(x, &v)));
            }
            self.mark_escape(x);
            let t = self.info.types.ptr(v.ty);
            return Ok(self.value(t));
        }
        let v = self.expr(x)?;
        if op == UnOp::Recv {
            return match self.info.types.ukind(v.ty) {
                Kind::Chan(ChanDir::Send, _) => err(e.pos, format!("invalid operation: cannot receive from send-only channel {}", self.describe(x, &v))),
                Kind::Chan(_, t) => Ok(TV { mode: Mode::CommaOk, ty: *t, val: None }),
                _ => err(e.pos, format!("invalid operation: cannot receive from non-channel {}", self.describe(x, &v))),
            };
        }
        let types = &self.info.types;
        let (ok, sym) = match op {
            UnOp::Not => (types.is_bool(v.ty), "!"),
            UnOp::Compl => (types.is_integer(v.ty), "^"),
            UnOp::Tilde => return err(e.pos, "cannot use ~ outside of interface or type constraint"),
            UnOp::Neg => (types.is_numeric(v.ty), "-"),
            _ => (types.is_numeric(v.ty), "+"),
        };
        if !ok {
            return err(e.pos, format!("invalid operation: operator {sym} not defined on {}", self.describe(x, &v)));
        }
        let Some(c) = &v.val else { return Ok(self.value(v.ty)) };
        let r = match (op, c) {
            (UnOp::Not, Const::Bool(b)) => Const::Bool(!b),
            (UnOp::Neg, Const::Int(i)) => Const::Int(-i),
            (UnOp::Neg, Const::Float(f)) => Const::Float(-f),
            (UnOp::Compl, Const::Int(i)) => Const::Int(constant::complement(i, types, v.ty)),
            (_, c) => c.clone(),
        };
        self.const_result(e, r, v.ty)
    }

    /// Checks that a typed constant result fits its type.
    fn const_result(&mut self, e: &Expr, v: Const, t: Ty) -> R<TV> {
        let b = self.info.types.basic(t).unwrap();
        match v.represent(b) {
            Some(v) => Ok(TV { mode: Mode::Const, ty: t, val: Some(v) }),
            None if self.info.types.is_untyped(t) => Ok(TV { mode: Mode::Const, ty: t, val: Some(v) }),
            None => err(e.pos, format!("cannot use {} (untyped constant) as {} value (overflows) or constant {} overflows {}", text(e), self.n(t),
                v.to_int().map(|i| i.to_string()).unwrap_or_default(), self.n(t))),
        }
    }

    pub(crate) fn binary(&mut self, e: &Expr, op: BinOp, xe: &Expr, ye: &Expr) -> R<TV> {
        let mut x = self.expr(xe)?;
        let mut y = self.expr(ye)?;
        if op.is_shift() {
            return self.shift(e, op, xe, x, ye, y);
        }
        // Bring untyped operands to a common type.
        let types = &self.info.types;
        let mismatch = |c: &Checker, x: &TV, y: &TV| {
            err(e.pos, format!("invalid operation: {} (mismatched types {} and {})", text(e), c.n(x.ty), c.n(y.ty)))
        };
        let (xu, yu) = (types.is_untyped(x.ty), types.is_untyped(y.ty));
        match (xu, yu) {
            (true, true) => {
                if types.is_numeric(x.ty) && types.is_numeric(y.ty) {
                    let t = x.ty.max(y.ty);
                    self.convert_untyped(&mut x, xe, t)?;
                    self.convert_untyped(&mut y, ye, t)?;
                } else if x.ty != y.ty {
                    return mismatch(self, &x, &y);
                }
            }
            (true, false) | (false, true) => {
                let (u, ue, t) = if xu { (&mut x, xe, y.ty) } else { (&mut y, ye, x.ty) };
                let nil = u.mode == Mode::Nil;
                if let Err(er) = self.convert_untyped(u, ue, t) {
                    if nil {
                        return err(ue.pos, format!("invalid operation: {} (mismatched types {} and untyped nil)", text(e), self.n(t)));
                    }
                    if er.msg.contains("(truncated)") || er.msg.contains("overflows") || er.msg.contains("shifted operand") {
                        return Err(er);
                    }
                    return mismatch(self, &x, &y);
                }
            }
            _ => {}
        }
        if op.is_comparison() {
            return self.comparison(e, op, xe, x, ye, y);
        }
        if x.ty != y.ty {
            return mismatch(self, &x, &y);
        }
        let types = &self.info.types;
        use BinOp::*;
        let ok = match op {
            Add => types.is_numeric(x.ty) || types.is_string(x.ty),
            Sub | Mul | Div => types.is_numeric(x.ty),
            LAnd | LOr => types.is_bool(x.ty),
            _ => types.is_integer(x.ty) || (types.is_untyped(x.ty) && x.val.as_ref().and_then(|v| v.to_int()).is_some() && y.val.as_ref().and_then(|v| v.to_int()).is_some()),
        };
        if !ok {
            return err(e.pos, format!("invalid operation: operator {} not defined on {}", op.text(), self.describe(xe, &x)));
        }
        if matches!(op, Div | Rem) && types.is_integer(x.ty) || (matches!(op, Div) && x.val.is_some()) {
            if let Some(v) = &y.val {
                if v.to_rat() == Some(Default::default()) {
                    return err(ye.pos, "invalid operation: division by zero");
                }
            }
        }
        if let (Some(a), Some(b)) = (&x.val, &y.val) {
            let v = constant::binary(op, a, b, types.is_integer(x.ty)).or_else(|m| err(e.pos, m))?;
            return self.const_result(e, v, x.ty);
        }
        Ok(self.value(x.ty))
    }

    fn comparison(&mut self, e: &Expr, op: BinOp, xe: &Expr, x: TV, ye: &Expr, y: TV) -> R<TV> {
        let types = &self.info.types;
        let bad = |why: String| err(e.pos, format!("invalid operation: {} ({why})", text(e)));
        let nil = x.mode == Mode::Nil || y.mode == Mode::Nil;
        if x.mode == Mode::Nil && y.mode == Mode::Nil {
            return bad("operator == not defined on nil".into());
        }
        if !nil && self.assignable(x.ty, y.ty).is_err() && self.assignable(y.ty, x.ty).is_err() {
            return bad(format!("mismatched types {} and {}", self.n(x.ty), self.n(y.ty)));
        }
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            if !nil {
                for t in [x.ty, y.ty] {
                    if !types.comparable(t) {
                        return bad(match types.ukind(t) {
                            Kind::Slice(_) => "slice can only be compared to nil".into(),
                            Kind::Map(..) => "map can only be compared to nil".into(),
                            Kind::Func(_) => "func can only be compared to nil".into(),
                            _ => format!("{} cannot be compared", self.n(t)),
                        });
                    }
                }
            }
        } else if !(types.is_numeric(x.ty) || types.is_string(x.ty)) {
            return bad(format!("operator {} not defined on {}", op.text(), self.kind_word(x.ty)));
        }
        if let (Some(a), Some(b)) = (&x.val, &y.val) {
            let v = constant::binary(op, a, b, false).or_else(|m| err(e.pos, m))?;
            return Ok(TV { mode: Mode::Const, ty: Basic::UntypedBool.ty(), val: Some(v) });
        }
        // The result's type is unrelated to the operands', so fix them now.
        for (op, e) in [(x, xe), (y, ye)] {
            let mut op = op;
            if op.mode != Mode::Nil {
                let t = self.info.types.default_type(op.ty);
                self.convert_untyped(&mut op, e, t)?;
            }
        }
        Ok(self.value(Basic::UntypedBool.ty()))
    }

    fn kind_word(&self, t: Ty) -> &'static str {
        match self.info.types.ukind(t) {
            Kind::Pointer(_) => "pointer", Kind::Struct(_) => "struct", Kind::Interface(_) => "interface",
            Kind::Chan(..) => "chan", Kind::Map(..) => "map", Kind::Slice(_) => "slice", Kind::Func(_) => "func",
            Kind::Array(..) => "array", _ => "bool",
        }
    }

    fn shift(&mut self, e: &Expr, op: BinOp, xe: &Expr, mut x: TV, ye: &Expr, mut y: TV) -> R<TV> {
        if let Some(v) = &y.val {
            match v.to_int() {
                Some(i) if i < BigInt::from(0) => return err(ye.pos, format!("invalid shift count {} (negative)", self.describe(ye, &y))),
                Some(_) if self.info.types.is_numeric(y.ty) => {}
                _ => return err(ye.pos, format!("invalid operation: shift count {} must be integer", self.describe(ye, &y))),
            }
            if self.info.types.is_untyped(y.ty) {
                self.convert_untyped(&mut y, ye, Basic::Uint.ty())?;
            }
        } else {
            if !self.info.types.is_integer(y.ty) {
                return err(ye.pos, format!("invalid operation: shift count {} must be integer", self.describe(ye, &y)));
            }
            self.convert_untyped(&mut y, ye, Basic::Uint.ty())?;
        }
        let untyped = self.info.types.is_untyped(x.ty);
        let int_const = x.val.as_ref().and_then(|v| v.to_int());
        if !(self.info.types.is_integer(x.ty) || (untyped && int_const.is_some())) {
            return err(e.pos, format!("invalid operation: shifted operand {} must be integer", self.describe(xe, &x)));
        }
        match (int_const, &y.val) {
            (Some(i), Some(n)) => {
                let n = n.to_i64().unwrap_or(i64::MAX);
                if n > 10_000 && op == BinOp::Shl {
                    return err(ye.pos, format!("invalid shift count {}", self.describe(ye, &y)));
                }
                let v = if op == BinOp::Shl { i << n } else { i >> n.min(100_000) };
                if self.info.types.is_float(x.ty) {
                    x.ty = Basic::UntypedInt.ty();
                }
                self.const_result(e, Const::Int(v), x.ty)
            }
            // A non-constant shift of an untyped constant takes its type from context.
            (Some(i), None) if untyped => {
                if self.info.types.is_float(x.ty) {
                    x = TV { mode: Mode::Const, ty: Basic::UntypedInt.ty(), val: Some(Const::Int(i)) };
                    self.record(xe, &x);
                }
                Ok(self.value(x.ty))
            }
            _ => Ok(self.value(x.ty)),
        }
    }

    // ---- primary expressions

    /// Marks the variable underlying an addressed operand as heap allocated.
    pub(crate) fn mark_escape(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Paren(x) => self.mark_escape(x),
            ExprKind::Ident(_) => {
                if let Some(o) = self.info.uses.get(&e.id) {
                    if let ObjKind::Var { escapes, .. } = &mut self.info.objs[*o as usize].kind {
                        *escapes = true;
                    }
                }
            }
            ExprKind::Selector(x, _) | ExprKind::Index(x, _) => {
                let through = self.info.tv.get(&x.id).map(|tv| self.info.types.ukind(tv.ty).clone());
                if matches!(through, Some(Kind::Struct(_) | Kind::Array(..))) {
                    self.mark_escape(x);
                }
            }
            _ => {}
        }
    }

    fn selector(&mut self, e: &Expr, x: &Expr, s: &Ident) -> R<TV> {
        if s.name == "_" {
            return err(s.pos, "cannot refer to blank field or method");
        }
        let op = self.raw(x, None)?;
        if matches!(op.mode, Mode::NoValue | Mode::Builtin(_)) || op.mode == Mode::Nil {
            return err(x.pos, format!("invalid use of {} in selector expression", self.describe(x, &op)));
        }
        let Some((sel, t, indirect)) = self.info.find(op.ty, &s.name) else {
            let mut why = String::new();
            if self.info.types.elem_of_ptr(op.ty).is_some_and(|t| self.info.types.is_interface(t)) {
                why = format!("type {} is pointer to interface, not interface", self.n(op.ty));
            }
            if why.is_empty() {
                why = format!("type {} has no field or method {}", self.n(op.ty), s.name);
            }
            return err(s.pos, format!("{}.{} undefined ({why})", text(x), s.name));
        };
        if op.mode == Mode::Type {
            let Kind::Func(mut f) = self.info.types.kind(t).clone() else {
                return err(s.pos, format!("{}.{} undefined (type {} has no method {})", text(x), s.name, self.n(op.ty), s.name));
            };
            if matches!(sel.kind, SelKind::Field) {
                return err(s.pos, format!("{}.{} undefined (type {} has no method {})", text(x), s.name, self.n(op.ty), s.name));
            }
            if let SelKind::Method { ptr_recv: true, .. } = sel.kind {
                if !indirect {
                    return err(s.pos, format!("invalid method expression {}.{} (needs pointer receiver (*{}).{})", text(x), s.name, text(x), s.name));
                }
            }
            if let SelKind::Method { obj, .. } = sel.kind {
                self.deps.insert(obj);
            }
            f.params.insert(0, op.ty);
            let t = self.info.types.mk(Kind::Func(f));
            self.info.selections.insert(e.id, Selection { path: sel.path, kind: SelKind::MethodExpr { name: s.name.clone() } });
            return Ok(self.value(t));
        }
        let r = match sel.kind {
            SelKind::Field => TV { mode: if op.mode == Mode::Var || indirect { Mode::Var } else { Mode::Value }, ty: t, val: None },
            SelKind::Method { obj, ptr_recv } => {
                if ptr_recv && !indirect {
                    if op.mode != Mode::Var {
                        return err(e.pos, format!("cannot call pointer method {} on {}", s.name, self.n(op.ty)));
                    }
                    self.mark_escape(x);
                }
                self.deps.insert(obj);
                self.value(t)
            }
            _ => self.value(t),
        };
        self.info.selections.insert(e.id, sel);
        Ok(r)
    }

    /// Checks an index; returns its value if constant.
    fn index_value(&mut self, i: &Expr, limit: Option<i64>) -> R<Option<i64>> {
        let mut op = self.expr(i)?;
        if op.mode == Mode::Const {
            let ok = self.info.types.is_integer(op.ty) || (self.info.types.is_untyped(op.ty) && op.val.as_ref().unwrap().to_int().is_some());
            if !ok {
                let what = if self.info.types.is_numeric(op.ty) && self.info.types.is_untyped(op.ty) { "truncated to int" } else { "must be integer" };
                return err(i.pos, format!("invalid argument: index {} {what}", self.describe(i, &op)));
            }
            let v = op.val.as_ref().unwrap().to_int().unwrap();
            if v < BigInt::from(0) {
                return err(i.pos, format!("invalid argument: index {} must not be negative", self.describe(i, &op)));
            }
            let t = Basic::Int.ty();
            self.convert_untyped(&mut op, i, t)?;
            let v = i64::try_from(v).unwrap_or(i64::MAX);
            if limit.is_some_and(|l| v >= l) {
                return err(i.pos, format!("invalid argument: index {v} out of bounds [0:{}]", limit.unwrap()));
            }
            return Ok(Some(v));
        }
        if !self.info.types.is_integer(op.ty) {
            return err(i.pos, format!("invalid argument: index {} must be integer", self.describe(i, &op)));
        }
        self.convert_untyped(&mut op, i, Basic::Int.ty())?;
        Ok(None)
    }

    fn index(&mut self, e: &Expr, x: &Expr, idx: &[Expr]) -> R<TV> {
        let op = self.raw(x, None)?;
        if op.mode == Mode::Type {
            return unsupported(e.pos, "type instantiation");
        }
        let op = if matches!(op.mode, Mode::Builtin(_) | Mode::NoValue) { self.expr(x)? } else { op };
        if idx.len() > 1 {
            return err(idx[1].pos, "unexpected comma; expecting ]");
        }
        let i = &idx[0];
        let r = |mode, ty| Ok(TV { mode, ty, val: None });
        match self.info.types.ukind(op.ty).clone() {
            Kind::Basic(Basic::String | Basic::UntypedString) => {
                let len = match &op.val {
                    Some(Const::Str(s)) => Some(s.len() as i64),
                    _ => None,
                };
                let v = self.index_value(i, len)?;
                if let (Some(Const::Str(s)), Some(_)) = (&op.val, v) {
                    let _ = s; // indexing a constant string is not constant
                }
                let mut op = op;
                self.convert_untyped(&mut op, x, Basic::String.ty())?;
                r(Mode::Value, Basic::Uint8.ty())
            }
            Kind::Slice(t) => {
                self.index_value(i, None)?;
                r(Mode::Var, t)
            }
            Kind::Array(n, t) => {
                self.index_value(i, Some(n))?;
                r(if op.mode == Mode::Var { Mode::Var } else { Mode::Value }, t)
            }
            Kind::Pointer(p) => match *self.info.types.ukind(p) {
                Kind::Array(n, t) => {
                    self.index_value(i, Some(n))?;
                    r(Mode::Var, t)
                }
                _ => err(e.pos, format!("invalid operation: cannot index {}", self.describe(x, &op))),
            },
            Kind::Map(k, v) => {
                self.assign_expr(i, k, "map index")?;
                r(Mode::MapIndex, v)
            }
            _ => err(e.pos, format!("invalid operation: cannot index {}", self.describe(x, &op))),
        }
    }

    fn slice_expr(&mut self, e: &Expr, x: &Expr, parts: &[Option<Box<Expr>>; 3]) -> R<TV> {
        let mut op = self.expr(x)?;
        let mut limit = None;
        let t = match self.info.types.ukind(op.ty).clone() {
            Kind::Basic(Basic::String | Basic::UntypedString) => {
                if parts[2].is_some() {
                    return err(e.pos, format!("invalid operation: 3-index slice of string"));
                }
                if let Some(Const::Str(s)) = &op.val {
                    limit = Some(s.len() as i64 + 1);
                }
                self.convert_untyped(&mut op, x, Basic::String.ty())?;
                if self.info.types.is_untyped(op.ty) { Basic::String.ty() } else { op.ty }
            }
            Kind::Slice(_) => op.ty,
            Kind::Array(n, t) => {
                if op.mode != Mode::Var {
                    return err(e.pos, format!("invalid operation: {} (slice of unaddressable value)", self.describe(x, &op)));
                }
                limit = Some(n + 1);
                self.mark_escape(x);
                self.info.types.slice(t)
            }
            Kind::Pointer(p) if matches!(self.info.types.ukind(p), Kind::Array(..)) => {
                let Kind::Array(n, t) = *self.info.types.ukind(p) else { unreachable!() };
                limit = Some(n + 1);
                self.info.types.slice(t)
            }
            _ => return err(e.pos, format!("cannot slice {}", self.describe(x, &op))),
        };
        let mut last = 0;
        for p in parts.iter().flatten() {
            if let Some(v) = self.index_value(p, limit)? {
                if v < last {
                    return err(p.pos, format!("invalid slice indices: {v} < {last}"));
                }
                last = v;
            }
        }
        Ok(self.value(t))
    }

    fn composite(&mut self, e: &Expr, ty: Option<&Expr>, elems: &[Element], hint: Option<Ty>) -> R<TV> {
        let t = match ty {
            Some(Expr { kind: ExprKind::ArrayType(ArrayLen::Auto, x), .. }) => {
                let el = self.ty(x)?;
                let n = self.array_elems(elems, el, None)?;
                let t = self.info.types.mk(Kind::Array(n, el));
                return Ok(self.value(t));
            }
            Some(x) => self.ty(x)?,
            None => match hint {
                Some(h) => h,
                None => return err(e.pos, "invalid composite literal type: missing type"),
            },
        };
        // An elided `&T` in an element of pointer type.
        let base = match self.info.types.ukind(t) {
            Kind::Pointer(b) if ty.is_none() => *b,
            _ => t,
        };
        match self.info.types.ukind(base).clone() {
            Kind::Struct(fields) => {
                if elems.iter().any(|e| e.key.is_some()) {
                    let mut seen = vec![];
                    for el in elems {
                        let Some(k) = &el.key else { return err(el.value.pos, "mixture of field:value and value elements in struct literal") };
                        let ExprKind::Ident(name) = &k.kind else {
                            return err(k.pos, format!("invalid field name {} in struct literal", text(k)));
                        };
                        let Some(i) = fields.iter().position(|f| f.name == *name) else {
                            if matches!(self.info.find(base, name), Some((Selection { kind: SelKind::Field, .. }, ..))) {
                                return unsupported(k.pos, "promoted field in struct literal");
                            }
                            return err(k.pos, format!("unknown field {name} in struct literal of type {}", self.n(base)));
                        };
                        if seen.contains(&i) {
                            return err(k.pos, format!("duplicate field name {name} in struct literal"));
                        }
                        seen.push(i);
                        self.assign_expr(&el.value, fields[i].ty, "struct literal")?;
                    }
                } else if !elems.is_empty() {
                    for (i, el) in elems.iter().enumerate() {
                        let Some(f) = fields.get(i) else { return err(el.value.pos, format!("too many values in struct literal of type {}", self.n(base))) };
                        self.assign_expr(&el.value, f.ty, "struct literal")?;
                    }
                    if elems.len() < fields.len() {
                        return err(e.pos, format!("too few values in struct literal of type {}", self.n(base)));
                    }
                }
            }
            Kind::Array(n, el) => {
                self.array_elems(elems, el, Some(n))?;
            }
            Kind::Slice(el) => {
                self.array_elems(elems, el, None)?;
            }
            Kind::Map(k, v) => {
                let mut seen: Vec<Const> = vec![];
                for el in elems {
                    let Some(key) = &el.key else { return err(el.value.pos, "missing key in map literal") };
                    let mut op = self.expr_hint(key, Some(k))?;
                    self.assign(&mut op, key, k, "map literal")?;
                    if let Some(c) = &op.val {
                        if !self.info.types.is_interface(k) {
                            if seen.contains(c) {
                                return err(key.pos, format!("duplicate key {} in map literal", text(key)));
                            }
                            seen.push(c.clone());
                        }
                    }
                    self.assign_expr(&el.value, v, "map literal")?;
                }
            }
            _ => return err(e.pos, format!("invalid composite literal type {}", self.n(t))),
        }
        Ok(self.value(t))
    }

    fn array_elems(&mut self, elems: &[Element], el: Ty, len: Option<i64>) -> R<i64> {
        let (mut i, mut max) = (0i64, 0i64);
        let mut seen = std::collections::HashSet::new();
        for e in elems {
            if let Some(k) = &e.key {
                match self.index_value(k, len)? {
                    Some(v) => i = v,
                    None => return err(k.pos, format!("index {} must be integer constant", text(k))),
                }
            } else if len.is_some_and(|l| i >= l) {
                return err(e.value.pos, format!("invalid argument: index {i} out of bounds [0:{}]", len.unwrap()));
            }
            if !seen.insert(i) {
                return err(e.value.pos, format!("duplicate index {i} in array or slice literal"));
            }
            self.assign_expr(&e.value, el, "array or slice literal")?;
            i += 1;
            max = max.max(i);
        }
        Ok(max)
    }

    // ---- calls

    pub(crate) fn call(&mut self, e: &Expr, fun: &Expr, args: &[Expr], spread: bool) -> R<TV> {
        let f = self.raw(fun, None)?;
        match f.mode {
            Mode::Type => {
                if args.len() != 1 {
                    let what = if args.is_empty() { "missing argument" } else { "too many arguments" };
                    return err(e.pos, format!("{what} in conversion to {}", self.n(f.ty)));
                }
                return self.conversion(e, &args[0], f.ty);
            }
            Mode::Builtin(b) => return self.builtin(e, b, args, spread),
            Mode::NoValue => return err(e.pos, format!("{} (no value) used as value", text(fun))),
            _ => {}
        }
        let Kind::Func(sig) = self.info.types.ukind(f.ty).clone() else {
            return err(e.pos, format!("invalid operation: cannot call non-function {}", self.describe(fun, &f)));
        };
        let what = format!("argument to {}", text(fun));
        let want = sig.params.len();
        let count_err = |c: &Checker, have: usize, n: Vec<String>| {
            let few = have < want;
            let w: Vec<_> = sig.params.iter().map(|t| c.n(*t)).collect();
            err(if few { e.pos } else { args.get(want).map(|a| a.pos).unwrap_or(e.pos) }, format!(
                "{} arguments in call to {}\n\thave ({})\n\twant ({})",
                if few { "not enough" } else { "too many" }, text(fun), n.join(", "), w.join(", ")))
        };
        // f(g()) where g returns several values.
        if args.len() == 1 && !spread {
            let a = self.raw(&args[0], sig.params.first().copied())?;
            if let Kind::Tuple(v) = self.info.types.kind(a.ty).clone() {
                if a.mode == Mode::NoValue {
                    return err(args[0].pos, format!("{} (no value) used as value", text(&args[0])));
                }
                let fixed = if sig.variadic { want - 1 } else { want };
                if v.len() < fixed || (!sig.variadic && v.len() > want) {
                    return count_err(self, v.len(), v.iter().map(|t| self.n(*t)).collect());
                }
                for (i, t) in v.iter().enumerate() {
                    let p = self.param(&sig, i);
                    self.check_assignable(*t, p, args[0].pos, &what)?;
                }
                return Ok(self.result(&sig));
            }
        }
        if spread && !sig.variadic {
            return err(args.last().unwrap().pos, format!("have (...) but function is not variadic: {}", text(fun)));
        }
        let bad = if spread || !sig.variadic { args.len() != want } else { args.len() < want - 1 };
        if bad {
            let mut names = vec![];
            for a in args {
                let t = self.expr(a)?;
                names.push(if self.info.types.is_numeric(t.ty) && self.info.types.is_untyped(t.ty) { "number".into() } else { self.n(t.ty) });
            }
            return count_err(self, args.len(), names);
        }
        for (i, a) in args.iter().enumerate() {
            let p = if spread { sig.params[i] } else { self.param(&sig, i) };
            self.assign_expr(a, p, &what)?;
        }
        Ok(self.result(&sig))
    }

    fn param(&self, sig: &Sig, i: usize) -> Ty {
        if sig.variadic && i + 1 >= sig.params.len() {
            let Kind::Slice(e) = self.info.types.ukind(*sig.params.last().unwrap()) else { unreachable!() };
            return *e;
        }
        sig.params[i]
    }
    fn result(&mut self, sig: &Sig) -> TV {
        let ty = self.info.types.tuple(&sig.results);
        TV { mode: if sig.results.is_empty() { Mode::NoValue } else { Mode::Value }, ty, val: None }
    }

    fn conversion(&mut self, e: &Expr, x: &Expr, t: Ty) -> R<TV> {
        let mut op = self.expr_hint(x, Some(t))?;
        let types = &self.info.types;
        if let (Some(v), Some(b)) = (&op.val, types.basic(t)) {
            // Constant conversion.
            if types.is_numeric(op.ty) && types.is_numeric(t) {
                let Some(v) = v.represent(b) else {
                    let why = if types.is_integer(t) && v.to_int().is_none() { "truncated" } else { "overflows" };
                    return err(x.pos, format!("cannot convert {} to type {} ({why})", self.describe(x, &op), self.n(t)));
                };
                return Ok(TV { mode: Mode::Const, ty: t, val: Some(v) });
            }
            if types.is_integer(op.ty) && types.is_string(t) {
                let c = v.to_i64().and_then(|i| u32::try_from(i).ok()).and_then(char::from_u32).unwrap_or('\u{fffd}');
                let v = Const::Str(c.to_string().into_bytes());
                return Ok(TV { mode: Mode::Const, ty: t, val: Some(v) });
            }
            if let Some(v) = v.represent(b) {
                return Ok(TV { mode: Mode::Const, ty: t, val: Some(v) });
            }
        }
        let fail = |c: &Checker, op: &TV| err(x.pos, format!("cannot convert {} to type {}", c.describe(x, op), c.n(t)));
        if types.is_untyped(op.ty) {
            let direct = op.mode == Mode::Nil || types.is_interface(t) || (types.basic(t).is_some() && !types.is_string(t)) || types.is_string(t) && types.is_string(op.ty);
            let target = if direct { t } else { types.default_type(op.ty) };
            if self.convert_untyped(&mut op, x, target).is_err() {
                return fail(self, &op);
            }
            if direct {
                return Ok(self.value(t));
            }
        }
        if self.convertible(op.ty, t) {
            return Ok(self.value(t));
        }
        let _ = e;
        fail(self, &op)
    }

    fn convertible(&self, v: Ty, t: Ty) -> bool {
        if self.assignable(v, t).is_ok() {
            return true;
        }
        let ty = &self.info.types;
        let (vu, tu) = (ty.under(v), ty.under(t));
        if self.identical_ignore_tags(vu, tu) {
            return true;
        }
        if let (Kind::Pointer(a), Kind::Pointer(b)) = (ty.kind(v), ty.kind(t)) {
            if self.identical_ignore_tags(ty.under(*a), ty.under(*b)) {
                return true;
            }
        }
        if ty.is_numeric(v) && ty.is_numeric(t) || (ty.is_string(t) && ty.is_integer(v)) {
            return true;
        }
        let bytes = |s: Ty| matches!(ty.kind(s), Kind::Slice(e) if matches!(ty.basic(*e), Some(Basic::Uint8 | Basic::Int32)));
        if ty.is_string(v) && bytes(tu) || ty.is_string(t) && bytes(vu) {
            return true;
        }
        if let Kind::Slice(a) = ty.kind(vu) {
            match ty.kind(tu) {
                Kind::Array(_, b) => return a == b,
                Kind::Pointer(p) => return matches!(ty.ukind(*p), Kind::Array(_, b) if a == b),
                _ => {}
            }
        }
        false
    }

    fn identical_ignore_tags(&self, a: Ty, b: Ty) -> bool {
        let ty = &self.info.types;
        match (ty.kind(a), ty.kind(b)) {
            (Kind::Struct(x), Kind::Struct(y)) => {
                x.len() == y.len()
                    && x.iter().zip(y).all(|(x, y)| x.name == y.name && x.embedded == y.embedded && self.identical_ignore_tags(x.ty, y.ty))
            }
            _ => a == b,
        }
    }

    fn builtin(&mut self, e: &Expr, b: Builtin, args: &[Expr], spread: bool) -> R<TV> {
        let name = format!("{b:?}").to_lowercase();
        let (min, max) = match b {
            Builtin::Recover => (0, 0),
            Builtin::Cap | Builtin::Clear | Builtin::Close | Builtin::Len | Builtin::New | Builtin::Panic => (1, 1),
            Builtin::Copy | Builtin::Delete => (2, 2),
            Builtin::Make => (1, 3),
            Builtin::Append | Builtin::Max | Builtin::Min => (1, usize::MAX),
            Builtin::Print | Builtin::Println => (0, usize::MAX),
        };
        if spread && b != Builtin::Append {
            return err(e.pos, format!("invalid operation: invalid use of ... with built-in {name}"));
        }
        if args.len() < min {
            return err(e.pos, format!("not enough arguments for {name}({}) (expected {min}, found {})", args.iter().map(text).collect::<Vec<_>>().join(", "), args.len()));
        }
        if args.len() > max {
            return err(e.pos, format!("too many arguments for {name}({}) (expected {max}, found {})", args.iter().map(text).collect::<Vec<_>>().join(", "), args.len()));
        }
        let void = TV { mode: Mode::NoValue, ty: VOID, val: None };
        let int = Basic::Int.ty();
        match b {
            Builtin::Len | Builtin::Cap => {
                let mut x = self.expr(&args[0])?;
                let mut t = x.ty;
                if let Some(p) = self.info.types.elem_of_ptr(t) {
                    if matches!(self.info.types.ukind(p), Kind::Array(..)) {
                        t = p;
                    }
                }
                if let (Some(Const::Str(s)), Builtin::Len) = (&x.val, b) {
                    return Ok(TV { mode: Mode::Const, ty: int, val: Some(Const::int(s.len() as i64)) });
                }
                match self.info.types.ukind(t) {
                    Kind::Array(n, _) if !has_call_or_recv(&args[0], &self.info) => {
                        return Ok(TV { mode: Mode::Const, ty: int, val: Some(Const::int(*n)) })
                    }
                    Kind::Array(..) | Kind::Slice(_) | Kind::Chan(..) => {}
                    Kind::Map(..) if b == Builtin::Len => {}
                    Kind::Basic(Basic::String | Basic::UntypedString) if b == Builtin::Len => {
                        self.convert_untyped(&mut x, &args[0], Basic::String.ty())?
                    }
                    _ => return err(args[0].pos, format!("invalid argument: {} for built-in {name}", self.describe(&args[0], &x))),
                }
                Ok(self.value(int))
            }
            Builtin::Append => {
                let s = self.expr(&args[0])?;
                if s.mode == Mode::Nil {
                    return err(args[0].pos, "first argument to append must be a typed slice; have untyped nil");
                }
                let Kind::Slice(el) = *self.info.types.ukind(s.ty) else {
                    return err(args[0].pos, format!("invalid argument: {} is not a slice", self.describe(&args[0], &s)));
                };
                if spread {
                    if args.len() != 2 {
                        return err(e.pos, "can only use ... with final argument in list");
                    }
                    let mut a = self.expr(&args[1])?;
                    if self.info.types.is_string(a.ty) && self.info.types.basic(el) == Some(Basic::Uint8) {
                        self.convert_untyped(&mut a, &args[1], Basic::String.ty())?;
                    } else {
                        let t = self.info.types.slice(el);
                        self.assign(&mut a, &args[1], t, "argument to append")?;
                    }
                } else {
                    for a in &args[1..] {
                        self.assign_expr(a, el, "argument to append")?;
                    }
                }
                Ok(self.value(s.ty))
            }
            Builtin::Copy => {
                let d = self.expr(&args[0])?;
                let mut s = self.expr(&args[1])?;
                let Kind::Slice(de) = *self.info.types.ukind(d.ty) else {
                    return err(e.pos, format!("invalid argument: copy expects slice arguments; found {} and {}", self.describe(&args[0], &d), self.describe(&args[1], &s)));
                };
                if self.info.types.is_string(s.ty) && self.info.types.basic(de) == Some(Basic::Uint8) {
                    self.convert_untyped(&mut s, &args[1], Basic::String.ty())?;
                    return Ok(self.value(int));
                }
                match self.info.types.ukind(s.ty) {
                    Kind::Slice(se) if *se == de => Ok(self.value(int)),
                    Kind::Slice(_) => err(e.pos, format!("invalid argument: arguments to copy {} and {} have different element types", self.describe(&args[0], &d), self.describe(&args[1], &s))),
                    _ => err(e.pos, format!("invalid argument: copy expects slice arguments; found {} and {}", self.describe(&args[0], &d), self.describe(&args[1], &s))),
                }
            }
            Builtin::Delete => {
                let m = self.expr(&args[0])?;
                let Kind::Map(k, _) = *self.info.types.ukind(m.ty) else {
                    return err(args[0].pos, format!("invalid argument: {} is not a map", self.describe(&args[0], &m)));
                };
                self.assign_expr(&args[1], k, "argument to delete")?;
                Ok(void)
            }
            Builtin::Clear => {
                let m = self.expr(&args[0])?;
                if !matches!(self.info.types.ukind(m.ty), Kind::Map(..) | Kind::Slice(_)) {
                    return err(args[0].pos, format!("invalid argument: clear({}) must be a map or slice", text(&args[0])));
                }
                Ok(void)
            }
            Builtin::Close => {
                let c = self.expr(&args[0])?;
                match self.info.types.ukind(c.ty) {
                    Kind::Chan(ChanDir::Recv, _) => err(args[0].pos, format!("invalid operation: cannot close receive-only channel {}", self.describe(&args[0], &c))),
                    Kind::Chan(..) => Ok(void),
                    _ => err(args[0].pos, format!("invalid operation: cannot close non-channel {}", self.describe(&args[0], &c))),
                }
            }
            Builtin::Make => {
                let t = self.ty(&args[0])?;
                let min = match self.info.types.ukind(t) {
                    Kind::Slice(_) => 2,
                    Kind::Map(..) | Kind::Chan(..) => 1,
                    _ => return err(args[0].pos, format!("invalid argument: cannot make {}; type must be slice, map, or channel", text(&args[0]))),
                };
                if args.len() < min || args.len() > min + 1 {
                    return err(e.pos, format!("invalid operation: {} expects {} or {} arguments; found {}", text(e), min, min + 1, args.len()));
                }
                let mut sizes = vec![];
                for a in &args[1..] {
                    sizes.extend(self.index_value(a, None)?);
                }
                if sizes.len() == 2 && sizes[0] > sizes[1] {
                    return err(args[1].pos, format!("invalid argument: length and capacity swapped"));
                }
                Ok(self.value(t))
            }
            Builtin::New => {
                let t = match self.try_ty(&args[0])? {
                    Some(t) => t,
                    None => self.default_expr(&args[0])?.ty, // new(expr), Go 1.26
                };
                let t = self.info.types.ptr(t);
                Ok(self.value(t))
            }
            Builtin::Panic => {
                self.assign_expr(&args[0], ANY, "argument to panic")?;
                Ok(void)
            }
            Builtin::Print | Builtin::Println => {
                if let [a] = args {
                    let op = self.raw(a, None)?;
                    if op.mode == Mode::Value && matches!(self.info.types.kind(op.ty), Kind::Tuple(_)) {
                        return Ok(void);
                    }
                }
                for a in args {
                    let op = self.expr(a)?;
                    if op.mode == Mode::Nil {
                        return err(a.pos, "use of untyped nil in argument to built-in ".to_string() + &name);
                    }
                    self.default_print(a, op)?;
                }
                Ok(void)
            }
            Builtin::Recover => {
                if let Some(f) = self.func.last() {
                    self.info.recovers.insert(f.pos);
                }
                Ok(self.value(ANY))
            }
            Builtin::Max | Builtin::Min => {
                let op = if b == Builtin::Max { BinOp::Gt } else { BinOp::Lt };
                let mut acc = self.expr(&args[0])?;
                for a in &args[1..] {
                    let mut x = self.expr(a)?;
                    let types = &self.info.types;
                    match (types.is_untyped(acc.ty), types.is_untyped(x.ty)) {
                        (true, true) => {
                            if !(types.is_numeric(acc.ty) && types.is_numeric(x.ty)) && acc.ty != x.ty {
                                return err(a.pos, format!("invalid argument: mismatched types {} (previous argument) and {} (type of {})", self.n(acc.ty), self.n(x.ty), text(a)));
                            }
                            acc.ty = acc.ty.max(x.ty);
                        }
                        (true, false) => {
                            let t = x.ty;
                            self.convert_untyped(&mut acc, &args[0], t)?;
                        }
                        (false, true) => self.convert_untyped(&mut x, a, acc.ty)?,
                        _ if acc.ty != x.ty => {
                            return err(a.pos, format!("invalid argument: mismatched types {} (previous argument) and {} (type of {})", self.n(acc.ty), self.n(x.ty), text(a)))
                        }
                        _ => {}
                    }
                    acc.val = match (acc.val.take(), x.val) {
                        (Some(p), Some(q)) => match constant::binary(op, &q, &p, false) {
                            Ok(Const::Bool(true)) => Some(q),
                            _ => Some(p),
                        },
                        _ => None,
                    };
                }
                let types = &self.info.types;
                if !(types.is_numeric(acc.ty) || types.is_string(acc.ty)) {
                    return err(args[0].pos, format!("invalid argument: {} cannot be ordered", self.describe(&args[0], &acc)));
                }
                if !types.is_untyped(acc.ty) {
                    let t = acc.ty;
                    for a in args {
                        let mut x = self.expr(a)?;
                        self.convert_untyped(&mut x, a, t)?;
                    }
                }
                acc.mode = if acc.val.is_some() { Mode::Const } else { Mode::Value };
                Ok(acc)
            }
        }
    }

    fn default_print(&mut self, a: &Expr, mut op: TV) -> R<()> {
        let mut t = self.info.types.default_type(op.ty);
        // print(1<<40): untyped integer constants that do not fit int print as int64/uint64.
        if op.val.is_some() && op.ty == Basic::UntypedInt.ty() && op.val.as_ref().unwrap().represent(Basic::Int).is_none() {
            t = Basic::Uint64.ty();
        }
        self.convert_untyped(&mut op, a, t)
    }
}

/// The operand of a non-constant shift inside an untyped expression.
fn untyped_shift<'a>(info: &Info, e: &'a Expr) -> Option<(&'a Expr, ())> {
    match &e.kind {
        ExprKind::Paren(x) | ExprKind::Unary(_, x) => untyped_shift(info, x),
        ExprKind::Binary(op, x, _) if op.is_shift() => info.tv.get(&e.id).filter(|t| t.val.is_none()).map(|_| (&**x, ())),
        ExprKind::Binary(op, x, y) if !op.is_comparison() => untyped_shift(info, x).or_else(|| untyped_shift(info, y)),
        _ => None,
    }
}

/// `len(x)` is constant only if x has no function calls or receives.
fn has_call_or_recv(e: &Expr, info: &Info) -> bool {
    match &e.kind {
        ExprKind::Call { fun, args, .. } => {
            let conv = matches!(info.tv.get(&fun.id), Some(TV { mode: Mode::Type, .. }));
            !conv && info.tv.get(&e.id).is_none_or(|t| t.mode != Mode::Const) || args.iter().any(|a| has_call_or_recv(a, info))
        }
        ExprKind::Unary(UnOp::Recv, _) => true,
        ExprKind::Paren(x) | ExprKind::Unary(_, x) | ExprKind::Star(x) | ExprKind::Selector(x, _) => has_call_or_recv(x, info),
        ExprKind::Binary(_, x, y) => has_call_or_recv(x, info) || has_call_or_recv(y, info),
        ExprKind::Index(x, i) => has_call_or_recv(x, info) || i.iter().any(|i| has_call_or_recv(i, info)),
        ExprKind::CompositeLit { elems, .. } => elems.iter().any(|e| has_call_or_recv(&e.value, info)),
        ExprKind::Slice(x, _) | ExprKind::TypeAssert(x, _) => has_call_or_recv(x, info),
        _ => false,
    }
}
