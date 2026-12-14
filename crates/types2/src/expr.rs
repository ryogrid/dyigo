//! Port of types2/expr.go.

use crate::constant::{self as constant, Const, Kind};
use crate::exprstring::unop_text;
use crate::types::*;
use crate::version::GO1_13;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;

/// Why a constant conversion failed (the error codes that callers distinguish).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConvError {
    Truncated,
    Overflow,
    Other,
}

/// The id of expressions made up by the checker. Nothing is recorded for them.
const DUMMY_ID: ExprId = ExprId::MAX;

/// An identifier standing for `e` in error messages.
fn dummy_name(e: E, name: String) -> E {
    Box::leak(Box::new(Expr { id: DUMMY_ID, pos: e.start(), op: e.op, end: e.end, kind: ExprKind::Ident(name) }))
}

/// The identifier `e` as an `Ident` node.
pub(crate) fn as_ident(e: E) -> Option<&'static Ident> {
    match &e.kind {
        ExprKind::Ident(name) => Some(Box::leak(Box::new(Ident { pos: e.pos, name: name.clone() }))),
        _ => None,
    }
}

pub(crate) fn unparen(mut e: E) -> E {
    while let ExprKind::Paren(x) = &e.kind {
        e = x;
    }
    e
}

/// An expression that may be missing, in messages.
fn opt_es(e: Option<E>) -> String {
    e.map_or("<nil>".into(), crate::exprstring::expr_string)
}

/// A constant value reduced to the simplest kind, for detecting duplicates:
/// 1.0 + 0i, 1.0 and 1 give the same key.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum KeyVal {
    Unknown,
    Bool(bool),
    Str(std::rc::Rc<[u8]>),
    Int(i128),
    /// The bits of a float64.
    Float(u64),
    Complex(u64, u64),
}

/// `None` if the value has no such key and is considered unique (`keyVal`).
pub(crate) fn key_val(x: &Const) -> Option<KeyVal> {
    let bits = |x: &Const| constant::float64_val(x).to_bits();
    Some(match x.kind() {
        Kind::Unknown => KeyVal::Unknown,
        Kind::Bool => KeyVal::Bool(constant::bool_val(x)),
        Kind::String => KeyVal::Str(constant::string_val(x)),
        Kind::Int => match (constant::int64_val(x), constant::uint64_val(x)) {
            (Some(i), _) => KeyVal::Int(i.into()),
            (_, Some(u)) => KeyVal::Int(u.into()),
            _ => return None,
        },
        Kind::Float => match constant::to_int(x) {
            i @ Const::Int(_) => return key_val(&i),
            _ => KeyVal::Float(bits(x)),
        },
        Kind::Complex => match constant::to_float(x) {
            Const::Unknown => KeyVal::Complex(bits(&constant::real(x)), bits(&constant::imag(x))),
            f => return key_val(&f),
        },
    })
}

impl Checker {
    /// Is the operator with this required property defined on `x`?
    fn op(&mut self, x: &Operand, defined: fn(&mut Checker, Ty) -> bool, op: &str) -> bool {
        if defined(self, x.typ) {
            return true;
        }
        self.error(x.pos(), format!("invalid operation: operator {op} not defined on {}", self.os(x)));
        false
    }

    /// The position of the operator of an operation, else the start.
    pub fn op_pos(&self, x: E) -> Pos {
        match x.kind {
            ExprKind::Unary(..) | ExprKind::Binary(..) | ExprKind::Star(_) => x.pos,
            _ => x.start(),
        }
    }

    /// The name of an operation that might overflow, or empty.
    pub fn op_name(&self, x: E) -> String {
        match x.kind {
            ExprKind::Unary(UnOp::Compl, _) => "bitwise complement",
            ExprKind::Binary(BinOp::Add, ..) => "addition",
            ExprKind::Binary(BinOp::Sub, ..) => "subtraction",
            ExprKind::Binary(BinOp::Xor, ..) => "bitwise XOR",
            ExprKind::Binary(BinOp::Mul, ..) => "multiplication",
            ExprKind::Binary(BinOp::Shl, ..) => "shift",
            _ => "",
        }
        .into()
    }

    pub fn unary(&mut self, x: &mut Operand, e: E) {
        let ExprKind::Unary(mut op, ref operand) = e.kind else { panic!("not a unary expression") };
        self.expr(None, x, operand);
        if !x.is_valid() {
            return;
        }

        match op {
            UnOp::Addr => {
                // spec: "As an exception to the addressability
                // requirement x may also be a composite literal."
                if !matches!(unparen(operand).kind, ExprKind::CompositeLit { .. }) && x.mode != Mode::Variable {
                    self.error(x.pos(), format!("invalid operation: cannot take address of {}", self.os(x)));
                    x.invalidate();
                    return;
                }
                x.mode = Mode::Value;
                x.typ = self.new_pointer(x.typ);
                return;
            }
            UnOp::Recv => {
                // We cannot receive a value with an incomplete type.
                let elem = self.chan_elem(x.pos(), x, true);
                if elem.is_some() && self.is_complete(elem) {
                    x.mode = Mode::CommaOk;
                    x.typ = elem;
                    self.env.has_call_or_recv = true;
                    return;
                }
                x.invalidate();
                return;
            }
            UnOp::Tilde => {
                // Provide a better error position and message than below.
                if !self.all_integer(x.typ) {
                    self.error(e.start(), "cannot use ~ outside of interface or type constraint");
                    x.invalidate();
                    return;
                }
                self.error(e.start(), "cannot use ~ outside of interface or type constraint (use ^ for bitwise complement)");
                op = UnOp::Compl;
            }
            _ => {}
        }

        let defined = match op {
            UnOp::Not => Checker::all_boolean,
            UnOp::Compl => Checker::all_integer,
            _ => Checker::all_numeric,
        };
        if !self.op(x, defined, unop_text(op)) {
            x.invalidate();
            return;
        }

        if x.mode == Mode::Constant {
            let val = x.val.take().unwrap_or(Const::Unknown);
            if val.is_unknown() {
                // Don't cause an error in the overflow check.
                x.val = Some(val);
                return;
            }
            let prec = if self.is_unsigned(x.typ) { self.sizeof(x.typ) as u32 * 8 } else { 0 };
            x.val = Some(constant::unary_op(op, &val, prec));
            x.expr = Some(e);
            self.overflow(x, self.op_pos(e));
            return;
        }

        x.mode = Mode::Value;
        // x.typ remains unchanged
    }

    /// The element type of channel `x` for a receive or send operation. If the
    /// operation is not valid, reports an error and returns NIL.
    pub fn chan_elem(&mut self, pos: Pos, x: &Operand, recv: bool) -> Ty {
        let u = self.common_under(x.typ, &mut |c, t, u| {
            if u.is_nil() {
                return Some("no specific channel type".into());
            }
            match c.ty(u) {
                Type::Chan { dir: ChanDir::Send, .. } if recv => Some(format!("send-only channel {}", c.ts(t))),
                Type::Chan { dir: ChanDir::Recv, .. } if !recv => Some(format!("receive-only channel {}", c.ts(t))),
                Type::Chan { .. } => None,
                _ => Some(format!("non-channel {}", c.ts(t))),
            }
        });
        let cause = match u {
            Ok(u) => match *self.ty(u) {
                Type::Chan { elem, .. } => return elem,
                _ => String::new(),
            },
            Err(cause) => cause,
        };
        let what = if recv { "receive from" } else { "send to" };
        let x_str = self.os(x);
        if self.is_type_param(x.typ) {
            self.error(pos, format!("invalid operation: cannot {what} {x_str}: {cause}"));
        } else {
            self.error(pos, format!("invalid operation: cannot {what} {cause} {x_str}"));
        }
        Ty::NIL
    }

    /// Updates the type of `x` to `typ`, and that of its operands depending on
    /// the kind of expression. If `typ` is still untyped and not final, only
    /// the remembered type changes. Otherwise type and value are recorded. A
    /// constant must then be representable as a value of `typ`, and the
    /// formerly untyped left operand of a non-constant shift must be an integer.
    pub fn update_expr_type(&mut self, x: E, typ: Ty, final_: bool) {
        let Some(old) = self.untyped.get(&x.id) else { return };
        let is_const = old.val.is_some();

        match &x.kind {
            // Built-in calls update their arguments if necessary; names and
            // literals have no operands.
            ExprKind::Call { .. } | ExprKind::Selector(..) => {}
            ExprKind::Ident(_) | ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Imag(_) | ExprKind::Char(_) | ExprKind::Str(_) => {}
            ExprKind::Paren(p) => self.update_expr_type(p, typ, final_),
            // The operands of constants are never materialized into typed
            // values. They are processed at the end of the type check.
            ExprKind::Unary(..) | ExprKind::Binary(..) if is_const => {}
            ExprKind::Unary(_, p) => self.update_expr_type(p, typ, final_),
            // The result type is independent of the operand types, which are final.
            ExprKind::Binary(op, ..) if op.is_comparison() => {}
            // The result type depends on the lhs only.
            ExprKind::Binary(op, lhs, _) if op.is_shift() => self.update_expr_type(lhs, typ, final_),
            ExprKind::Binary(_, lhs, rhs) => {
                self.update_expr_type(lhs, typ, final_);
                self.update_expr_type(rhs, typ, final_);
            }
            // Other expressions are never untyped.
            _ => return,
        }

        // If the new type is not final and still untyped, just update the recorded type.
        if !final_ && self.is_untyped(typ) {
            if let Some(old) = self.untyped.get_mut(&x.id) {
                old.typ = typ;
            }
            return;
        }

        // Otherwise we have the final (typed or untyped) type.
        let Some(old) = self.untyped.remove(&x.id) else { return };

        // The lhs of a shift must be an integer. If it is a constant, it must
        // also be representable in the specific type, as checked below.
        if old.is_lhs && !self.all_integer(typ) {
            let msg = format!("invalid operation: shifted operand {} (type {}) must be integer", self.es(x), self.ts(typ));
            self.error(x.start(), msg);
            return;
        }
        let mut val = old.val;
        if val.is_some() {
            let mut c = Operand { mode: old.mode, expr: Some(x), typ: old.typ, val, ..Operand::default() };
            self.convert_untyped(&mut c, typ);
            if !c.is_valid() {
                return;
            }
            // Unlike the oracle, record the value rounded to the final type
            // for subexpressions (such as parenthesized ones) as well.
            val = c.val;
        }

        self.record_type_and_value(x, old.mode, typ, &val.unwrap_or(Const::Unknown));
    }

    pub fn update_expr_val(&mut self, x: E, val: &Const) {
        if let Some(info) = self.untyped.get_mut(&x.id) {
            info.val = Some(val.clone());
        }
    }

    /// `implicitTypeAndValue`: the type of `x` when used where `target` is
    /// expected, and its value if that changes.
    pub fn implicit_type_and_value(&mut self, x: &Operand, target: Ty) -> Result<(Ty, Option<Const>), ConvError> {
        if !x.is_valid() || self.is_typed(x.typ) || !self.is_valid(target) {
            return Ok((x.typ, None));
        }
        // x is untyped

        if self.is_untyped(target) {
            // Both are untyped.
            let m = self.max_type(x.typ, target);
            return if m.is_some() { Ok((m, None)) } else { Err(ConvError::Other) };
        }

        if self.operand_is_nil(x) {
            return if self.has_nil(target) { Ok((target, None)) } else { Err(ConvError::Other) };
        }

        let u = self.underlying(target);
        match *self.ty(u) {
            Type::Basic(..) => {
                if x.mode == Mode::Constant {
                    return Ok((target, Some(self.representation(x, u)?)));
                }
                // Non-constant untyped values may be the result of comparisons
                // (untyped bool) or rhs operands of shifts whose check is delayed.
                let Type::Basic(kind, _) = *self.ty(x.typ) else { return Err(ConvError::Other) };
                let ok = match kind {
                    BasicKind::UntypedBool => self.is_boolean(target),
                    BasicKind::UntypedInt | BasicKind::UntypedRune | BasicKind::UntypedFloat | BasicKind::UntypedComplex => self.is_numeric(target),
                    BasicKind::UntypedString => self.is_string(target),
                    _ => false,
                };
                if ok { Ok((target, None)) } else { Err(ConvError::Other) }
            }
            Type::Interface(_) => {
                if self.is_type_param(target) {
                    let ok = self.under_is(target, &mut |c, u| u.is_some() && c.implicit_type_and_value(x, u).is_ok_and(|(t, _)| t.is_some()));
                    return if ok { Ok((target, None)) } else { Err(ConvError::Other) };
                }
                // Values must have concrete dynamic types: use the default
                // type rather than the interface.
                if !self.iface_empty(u) {
                    return Err(ConvError::Other); // cannot assign untyped values to non-empty interfaces
                }
                Ok((self.default_type(x.typ), None))
            }
            _ => Err(ConvError::Other),
        }
    }

    /// If `switch_case` is set, `op` is ignored.
    pub fn comparison(&mut self, x: &mut Operand, y: &mut Operand, op: BinOp, switch_case: bool) {
        // Avoid spurious errors if any of the operands has an invalid type.
        if !self.is_valid(x.typ) || !self.is_valid(y.typ) {
            x.invalidate();
            return;
        }
        let op = if switch_case { BinOp::Eq } else { op };

        if let Err((mut at_y, mut cause)) = self.comparison_defined(x, y, op) {
            if cause.is_empty() {
                let (px, py) = (self.is_type_param(x.typ), self.is_type_param(y.typ));
                if px || py {
                    if !px {
                        at_y = true;
                    }
                    let t = if at_y { y.typ } else { x.typ };
                    cause = format!("type parameter {} cannot use operator {}", self.ts(t), op.text());
                } else {
                    let t = if at_y { y.typ } else { x.typ };
                    let mut what = self.composite_kind(t);
                    if what.is_empty() {
                        what = self.ts(t);
                    }
                    cause = format!("operator {} not defined on {what}", op.text());
                }
            }
            let (xs, ys) = (opt_es(x.expr), opt_es(y.expr));
            if switch_case {
                // The error position is always at the first operand.
                self.error(x.pos(), format!("invalid case {xs} in switch on {ys} ({cause})"));
            } else {
                let pos = if at_y { y.pos() } else { x.pos() };
                self.error(pos, format!("invalid operation: {xs} {} {ys} ({cause})", op.text()));
            }
            x.invalidate();
            return;
        }

        if let (Mode::Constant, Mode::Constant, Some(a), Some(b)) = (x.mode, y.mode, &x.val, &y.val) {
            // The operands are never materialized; no need to update their types.
            x.val = Some(Const::Bool(constant::compare(a, op, b)));
        } else {
            x.mode = Mode::Value;
            // The operands have now their final types, which at run-time will
            // be materialized: the default types if they are still untyped.
            for z in [&*x, &*y] {
                let t = self.default_type(z.typ);
                if let Some(e) = z.expr {
                    self.update_expr_type(e, t, true);
                }
            }
        }

        // spec: "Comparison operators compare two operands and yield
        //        an untyped boolean value."
        x.typ = BasicKind::UntypedBool.ty();
    }

    /// The error says whether it is about y, and the cause, which may be empty.
    fn comparison_defined(&mut self, x: &Operand, y: &Operand, op: BinOp) -> Result<(), (bool, String)> {
        // spec: "In any comparison, the first operand must be assignable
        // to the type of the second operand, or vice versa."
        if !self.assignable_to(x, y.typ, &mut String::new()) && !self.assignable_to(y, x.typ, &mut String::new()) {
            // Only after seeing the 2nd operand we know about the mismatch.
            return Err((true, format!("mismatched types {} and {}", self.ts(x.typ), self.ts(y.typ))));
        }

        if matches!(op, BinOp::Eq | BinOp::Ne) {
            // spec: "The equality operators == and != apply to operands that are comparable."
            let x_nil = self.operand_is_nil(x);
            if x_nil || self.operand_is_nil(y) {
                // The other operand's type must have nil. This should only
                // fail for "nil == nil".
                return if self.has_nil(if x_nil { y.typ } else { x.typ }) { Ok(()) } else { Err((true, String::new())) };
            }
            if !self.comparable(x.typ) {
                return Err((false, self.incomparable_cause(x.typ)));
            }
            if !self.comparable(y.typ) {
                return Err((true, self.incomparable_cause(y.typ)));
            }
            return Ok(());
        }
        // spec: The ordering operators <, <=, >, and >= apply to operands that are ordered."
        if !self.all_ordered(x.typ) {
            return Err((false, String::new()));
        }
        if !self.all_ordered(y.typ) {
            return Err((true, String::new()));
        }
        Ok(())
    }

    /// A more specific cause why `typ` is not comparable, or empty.
    pub fn incomparable_cause(&mut self, typ: Ty) -> String {
        let u = self.underlying(typ);
        if matches!(self.ty(u), Type::Slice(_) | Type::Signature(_) | Type::Map { .. }) {
            return self.composite_kind(typ) + " can only be compared to nil";
        }
        self.comparable_type(typ, true).unwrap_or_default()
    }

    /// `e` is the shift expression; it may be missing for non-constant shifts.
    pub fn shift(&mut self, x: &mut Operand, y: &mut Operand, e: Option<E>, op: BinOp) {
        let to_int = |x: &Operand| if x.mode == Mode::Constant { x.val.as_ref().map(constant::to_int) } else { None };

        // The lhs must be of integer type or an untyped constant representable as an integer.
        let xval = to_int(x);
        if !(self.all_integer(x.typ) || self.is_untyped(x.typ) && matches!(xval, Some(Const::Int(_)))) {
            self.error(x.pos(), format!("invalid operation: shifted operand {} must be integer", self.os(x)));
            x.invalidate();
            return;
        }

        // spec: "The right operand in a shift expression must have integer type
        // or be an untyped constant representable by a value of type uint."

        // Check that constants are representable by uint, but do not convert them.
        let yval = to_int(y);
        if y.mode == Mode::Constant {
            // Provide a good error message for negative shift counts.
            if yval.as_ref().is_some_and(|v| v.kind() == Kind::Int && constant::sign(v) < 0) {
                self.error(y.pos(), format!("invalid operation: negative shift count {}", self.os(y)));
                x.invalidate();
                return;
            }
            if self.is_untyped(y.typ) {
                self.representable(y, BasicKind::Uint.ty());
                if !y.is_valid() {
                    x.invalidate();
                    return;
                }
            }
        } else if self.all_integer(y.typ) {
            if !self.all_unsigned(y.typ) && !self.allow_version(GO1_13) {
                let what = format!("invalid operation: signed shift count {}", self.os(y));
                self.verify_version(y.pos(), GO1_13, &what);
                x.invalidate();
                return;
            }
        } else if self.is_untyped(y.typ) {
            // This is incorrect, but preserves pre-existing behavior (go.dev/issue/47410).
            self.convert_untyped(y, BasicKind::Uint.ty());
            if !y.is_valid() {
                x.invalidate();
                return;
            }
        } else {
            self.error(y.pos(), format!("invalid operation: shift count {} must be integer", self.os(y)));
            x.invalidate();
            return;
        }

        if x.mode == Mode::Constant {
            if y.mode == Mode::Constant {
                let unknown = |v: &Option<Const>| v.as_ref().is_none_or(Const::is_unknown);
                let result_unknown = unknown(&x.val) || unknown(&y.val);
                if !result_unknown {
                    // rhs must be within reasonable bounds in constant shifts
                    const SHIFT_BOUND: u64 = 1023 - 1 + 52; // so we can express smallestFloat64
                    let s = yval.as_ref().and_then(constant::uint64_val).filter(|s| *s <= SHIFT_BOUND);
                    let Some(s) = s else {
                        self.error(y.pos(), format!("invalid operation: invalid shift count {}", self.os(y)));
                        x.invalidate();
                        return;
                    };
                    x.val = Some(constant::shift(&xval.unwrap_or(Const::Unknown), op, s as u32));
                } else {
                    x.val = Some(Const::Unknown);
                }
                // The lhs is representable as an integer but may not be one
                // (e.g., 2.0, an untyped float). The result is.
                if !self.is_integer(x.typ) {
                    x.typ = BasicKind::UntypedInt.ty();
                }
                if !result_unknown {
                    x.expr = e.or(x.expr);
                    let pos = e.map_or(0, |e| self.op_pos(e));
                    self.overflow(x, pos);
                }
                return;
            }

            // non-constant shift with constant lhs
            if self.is_untyped(x.typ) {
                // spec: "If the left operand of a non-constant shift
                // expression is an untyped constant, the type of the
                // constant is what it would be if the shift expression
                // were replaced by its left operand alone.".
                //
                // Delay operand checking until we know the final type
                // by marking the lhs expression as lhs shift operand.
                // It may be missing in the map in incorrect programs.
                if let Some(info) = x.expr.and_then(|e| self.untyped.get_mut(&e.id)) {
                    info.is_lhs = true;
                }
                // keep x's type
                x.mode = Mode::Value;
                return;
            }
        }

        // non-constant shift - lhs must be an integer
        if !self.all_integer(x.typ) {
            self.error(x.pos(), format!("invalid operation: shifted operand {} must be integer", self.os(x)));
            x.invalidate();
            return;
        }

        x.mode = Mode::Value;
    }

    /// `e` is the binary expression; it may be missing for assignment
    /// operations, where it is implicit.
    pub fn binary(&mut self, x: &mut Operand, e: Option<E>, lhs: E, rhs: E, op: BinOp) {
        let mut y = Operand::default();
        self.expr(None, x, lhs);
        self.expr(None, &mut y, rhs);

        if !x.is_valid() {
            return;
        }
        if !y.is_valid() {
            x.invalidate();
            x.expr = y.expr;
            return;
        }

        if op.is_shift() {
            self.shift(x, &mut y, e, op);
            return;
        }

        self.match_types(x, &mut y);
        if !x.is_valid() {
            return;
        }

        if op.is_comparison() {
            self.comparison(x, &mut y, op, false);
            return;
        }

        if !self.identical(x.typ, y.typ) {
            // Invalid types had an error reported elsewhere.
            if self.is_valid(x.typ) && self.is_valid(y.typ) {
                let what = match e {
                    Some(e) => self.es(e),
                    None => format!("{} {}= {}", self.es(lhs), op.text(), self.es(rhs)),
                };
                let msg = format!("invalid operation: {what} (mismatched types {} and {})", self.ts(x.typ), self.ts(y.typ));
                self.error(x.pos(), msg);
            }
            x.invalidate();
            return;
        }

        let defined = match op {
            BinOp::Add => Checker::all_numeric_or_string,
            BinOp::Sub | BinOp::Mul | BinOp::Div => Checker::all_numeric,
            BinOp::LAnd | BinOp::LOr => Checker::all_boolean,
            _ => Checker::all_integer,
        };
        if !self.op(x, defined, op.text()) {
            x.invalidate();
            return;
        }

        if let (BinOp::Div | BinOp::Rem, Mode::Constant, Some(d)) = (op, y.mode, &y.val) {
            // check for zero divisor
            let mut zero = (x.mode == Mode::Constant || self.all_integer(x.typ)) && constant::sign(d) == 0;
            // check for divisor underflow in complex division (go.dev/issue/20227)
            if !zero && x.mode == Mode::Constant && self.is_complex(x.typ) {
                let underflows = |v: &Const| constant::sign(&constant::binary_op(v, BinOp::Mul, v)) == 0;
                zero = underflows(&constant::real(d)) && underflows(&constant::imag(d));
            }
            if zero {
                self.error(y.pos(), "invalid operation: division by zero");
                x.invalidate();
                return;
            }
        }

        if x.mode == Mode::Constant && y.mode == Mode::Constant {
            let a = x.val.take().unwrap_or(Const::Unknown);
            let b = y.val.take().unwrap_or(Const::Unknown);
            if a.is_unknown() || b.is_unknown() {
                x.val = Some(Const::Unknown);
                return;
            }
            let pos = e.map_or(0, |e| self.op_pos(e));
            x.expr = e.or(x.expr);
            if let (Const::Str(a), Const::Str(b)) = (&a, &b) {
                if self.string_too_long(a.len() as i64 + b.len() as i64, pos) {
                    x.val = Some(Const::Unknown);
                    return;
                }
            }
            // force integer division for integer operands
            x.val = Some(if op == BinOp::Div && self.is_integer(x.typ) { constant::int_quo(&a, &b) } else { constant::binary_op(&a, op, &b) });
            self.overflow(x, pos);
            return;
        }

        x.mode = Mode::Value;
        // x.typ is unchanged
    }

    /// Attempts to convert untyped operands such that the types match. If an
    /// error occurs, `x` is invalid.
    pub fn match_types(&mut self, x: &mut Operand, y: &mut Operand) {
        if self.may_convert(x, y) {
            self.convert_untyped(x, y.typ);
            if !x.is_valid() {
                return;
            }
            self.convert_untyped(y, x.typ);
            if !y.is_valid() {
                x.invalidate();
            }
        }
    }

    /// May the operands have matching types after converting one untyped
    /// operand to the type of the other? If so a failure of the conversion is
    /// reported, else a type mismatch.
    fn may_convert(&mut self, x: &Operand, y: &Operand) -> bool {
        // If both operands are typed, there's no need for an implicit conversion.
        if self.is_typed(x.typ) && self.is_typed(y.typ) {
            return false;
        }
        // A numeric type can only convert to another numeric type.
        if self.all_numeric(x.typ) != self.all_numeric(y.typ) {
            return false;
        }
        // An untyped operand may convert to its default type when paired with an empty interface.
        if self.is_non_type_param_interface(x.typ) || self.is_non_type_param_interface(y.typ) {
            return true;
        }
        // Likewise for boolean and string types.
        if self.all_boolean(x.typ) != self.all_boolean(y.typ) || self.all_string(x.typ) != self.all_string(y.typ) {
            return false;
        }
        // Untyped nil can only convert to a type that has a nil.
        if self.operand_is_nil(x) {
            return self.has_nil(y.typ);
        }
        if self.operand_is_nil(y) {
            return self.has_nil(x.typ);
        }
        // An untyped operand cannot convert to a pointer.
        !self.is_pointer(x.typ) && !self.is_pointer(y.typ)
    }

    /// `None` if `typ` (which may be NIL) is not a signature.
    pub fn new_target(&mut self, typ: Ty, desc: &str) -> Option<Target> {
        if typ.is_nil() {
            return None;
        }
        let sig = self.common_under(typ, &mut |_, _, _| None).ok()?;
        matches!(self.ty(sig), Type::Signature(_)).then(|| Target { sig, desc: desc.into() })
    }

    /// Type-checks `e` and initializes `x` with its value or type. If an error
    /// occurred, `x` is invalid. If `e` is a generic function, the target `t`
    /// is used to infer its type arguments. `hint` is the type of a composite
    /// literal element, or NIL. If `allow_generic` is set, the operand may be
    /// an uninstantiated type or function.
    pub fn raw_expr(&mut self, t: Option<&Target>, x: &mut Operand, e: E, hint: Ty, allow_generic: bool) -> ExprClass {
        let kind = self.expr_internal(t, x, e, hint);
        if !allow_generic {
            self.non_generic(t, x);
        }
        self.record(x);
        kind
    }

    /// Reports an error and invalidates `x` if it is a generic type, or a
    /// generic function whose type arguments cannot be inferred from `t`.
    pub fn non_generic(&mut self, t: Option<&Target>, x: &mut Operand) {
        if !x.is_valid() || x.mode == Mode::NoValue {
            return;
        }
        let what = match self.ty(x.typ) {
            Type::Alias(_) | Type::Named(_) => {
                if !self.is_generic(x.typ) {
                    return;
                }
                "type"
            }
            Type::Signature(s) if !s.tparams.is_empty() => {
                if t.is_some() {
                    let pos = x.expr.map_or(0, |e| e.pos);
                    self.func_inst(t, pos, x, None, true);
                    return;
                }
                "function"
            }
            _ => return,
        };
        self.error(x.pos(), format!("cannot use generic {what} {} without instantiation", opt_es(x.expr)));
        x.invalidate();
        x.typ = INVALID;
    }

    /// The core of type checking of expressions. Must only be called by `raw_expr`.
    pub fn expr_internal(&mut self, t: Option<&Target>, x: &mut Operand, e: E, hint: Ty) -> ExprClass {
        // make sure x has a valid state in case of bailout
        x.invalidate();
        x.typ = INVALID;

        let ok = match &e.kind {
            ExprKind::Bad => false, // error was reported before
            ExprKind::Ident(_) => {
                self.ident(x, e, false);
                true
            }
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Imag(_) | ExprKind::Char(_) | ExprKind::Str(_) => {
                self.basic_lit(x, e);
                x.is_valid()
            }
            ExprKind::FuncLit { .. } => {
                self.func_lit(x, e);
                x.is_valid()
            }
            ExprKind::CompositeLit { .. } => {
                self.composite_lit(x, e, hint);
                x.is_valid()
            }
            ExprKind::Paren(p) => {
                // type inference doesn't go past parentheses
                let kind = self.raw_expr(None, x, p, Ty::NIL, false);
                x.expr = Some(e);
                return kind;
            }
            ExprKind::Selector(..) => {
                self.selector(x, e, false);
                true
            }
            ExprKind::Index(..) => {
                if self.index_expr(x, e) {
                    self.func_inst(t, e.pos, x, Some(e), true);
                }
                x.is_valid()
            }
            ExprKind::Slice(..) => {
                self.slice_expr(x, e);
                x.is_valid()
            }
            ExprKind::TypeAssert(p, Some(typ)) => self.type_assert_expr(x, e, p, typ),
            ExprKind::TypeAssert(p, None) => {
                // x.(type) expressions are handled explicitly in type switches
                self.error(e.start(), "invalid syntax tree: use of .(type) outside type switch");
                self.use_(&[p]);
                false
            }
            ExprKind::Call { .. } => return self.call_expr(x, e),
            ExprKind::Star(p) => self.star_expr(x, p),
            ExprKind::Unary(op, _) => {
                self.unary(x, e);
                if x.is_valid() && *op == UnOp::Recv {
                    x.expr = Some(e);
                    return ExprClass::Statement; // receive operations may appear in statement context
                }
                x.is_valid()
            }
            ExprKind::Binary(op, lhs, rhs) => {
                self.binary(x, Some(e), lhs, rhs, *op);
                x.is_valid()
            }
            ExprKind::ArrayType(..) | ExprKind::SliceType(_) | ExprKind::StructType(_) | ExprKind::FuncType(_)
            | ExprKind::InterfaceType(_) | ExprKind::MapType(..) | ExprKind::ChanType(..) => {
                x.mode = Mode::TypExpr;
                x.typ = self.typ(e);
                true
            }
        };

        x.expr = Some(e);
        if !ok {
            x.invalidate();
            return ExprClass::Statement; // avoid follow-up errors
        }
        ExprClass::Expression
    }

    fn type_assert_expr(&mut self, x: &mut Operand, e: E, operand: E, typ: E) -> bool {
        self.expr(None, x, operand);
        if !x.is_valid() {
            return false;
        }
        if self.is_type_param(x.typ) {
            self.error(x.pos(), format!("invalid operation: cannot use type assertion on type parameter value {}", self.os(x)));
            return false;
        }
        let u = self.underlying(x.typ);
        if !matches!(self.ty(u), Type::Interface(_)) {
            self.error(x.pos(), format!("invalid operation: {} is not an interface", self.os(x)));
            return false;
        }
        let t = self.var_type(typ);
        // We cannot assert to an incomplete type.
        if !self.is_valid(t) || !self.is_complete(t) {
            return false;
        }
        self.type_assertion(e, x, t, false);
        x.mode = Mode::CommaOk;
        x.typ = t;
        true
    }

    /// Pointer indirection or pointer type.
    fn star_expr(&mut self, x: &mut Operand, operand: E) -> bool {
        self.expr_or_type(x, operand, false);
        match x.mode {
            Mode::Invalid => false,
            Mode::TypExpr => {
                self.valid_var_type(operand, x.typ);
                x.typ = self.new_pointer(x.typ);
                true
            }
            _ => {
                let mut base = Ty::NIL;
                let ok = self.under_is(x.typ, &mut |c, u| {
                    let Type::Pointer(b) = *c.ty(u) else {
                        c.error(x.pos(), format!("invalid operation: cannot indirect {}", c.os(x)));
                        return false;
                    };
                    if base.is_some() && !c.identical(b, base) {
                        c.error(x.pos(), format!("invalid operation: pointers of {} must have identical base types", c.os(x)));
                        return false;
                    }
                    base = b;
                    true
                });
                // We cannot dereference a pointer with an incomplete base type.
                if !ok || !self.is_complete(base) {
                    return false;
                }
                x.mode = Mode::Variable;
                x.typ = base;
                true
            }
        }
    }

    /// Checks x.(T). The type of `x` must be an interface.
    pub fn type_assertion(&mut self, e: E, x: &Operand, t: Ty, type_switch: bool) {
        let mut cause = String::new();
        if self.assertable_to(x.typ, t, &mut cause) {
            return;
        }
        let (es, ts) = (self.es(e), self.ts(t));
        let msg = if type_switch {
            format!("impossible type switch case: {es}\n\t{} cannot have dynamic type {ts} {cause}", self.os(x))
        } else {
            format!("impossible type assertion: {es}\n\t{ts} does not implement {} {cause}", self.ts(x.typ))
        };
        self.error(e.start(), msg);
    }

    /// Type-checks `e`, which must be a single value. If an error occurred, `x`
    /// is invalid. `t` is used to infer type arguments of generic functions.
    pub fn expr(&mut self, t: Option<&Target>, x: &mut Operand, e: E) {
        self.raw_expr(t, x, e, Ty::NIL, false);
        self.exclude(x, 1 << Mode::NoValue as usize | 1 << Mode::Builtin as usize | 1 << Mode::TypExpr as usize);
        self.single_value(x);
    }

    /// Like `expr` but the result may also be generic.
    pub fn generic_expr(&mut self, x: &mut Operand, e: E, hint: Ty) {
        self.raw_expr(None, x, e, hint, true);
        self.exclude(x, 1 << Mode::NoValue as usize | 1 << Mode::Builtin as usize | 1 << Mode::TypExpr as usize);
        self.single_value(x);
    }

    /// Type-checks `e` and returns its value or values. If `allow_comma_ok` is
    /// set and `e` is a map index, comma-ok or comma-err expression, the result
    /// is the value of `e`, an untyped bool or error value, and true. If an
    /// error occurred, the first operand is invalid.
    pub fn multi_expr(&mut self, e: E, allow_comma_ok: bool) -> (Vec<Operand>, bool) {
        let mut x = Operand::default();
        self.raw_expr(None, &mut x, e, Ty::NIL, false);
        self.exclude(&mut x, 1 << Mode::NoValue as usize | 1 << Mode::Builtin as usize | 1 << Mode::TypExpr as usize);

        // The made up expressions, in place of e, give better error messages.
        let value = |typ, what| Operand { mode: Mode::Value, expr: Some(dummy_name(e, what)), typ, ..Operand::default() };
        if x.is_valid() {
            if let Type::Tuple(vars) = self.ty(x.typ) {
                let list = vars.iter().enumerate().map(|(i, v)| value(self.obj_type(*v), nth(i + 1, "function result")));
                return (list.collect(), false);
            }
        }

        // exactly one (possibly invalid or comma-ok) value
        if allow_comma_ok && matches!(x.mode, Mode::MapIndex | Mode::CommaOk | Mode::CommaErr) {
            let ok = if x.mode == Mode::CommaErr {
                value(self.error_type, "err value of (comma, err) expression".into())
            } else {
                value(BasicKind::UntypedBool.ty(), "ok value of (comma, ok) expression".into())
            };
            return (vec![x, ok], true);
        }
        (vec![x], false)
    }

    /// Type-checks expression or type `e`. If an error occurred, `x` is
    /// invalid. If `allow_generic` is set, the operand may be uninstantiated.
    pub fn expr_or_type(&mut self, x: &mut Operand, e: E, allow_generic: bool) {
        self.raw_expr(None, x, e, Ty::NIL, allow_generic);
        self.exclude(x, 1 << Mode::NoValue as usize);
        self.single_value(x);
    }

    /// Reports an error and invalidates `x` if its mode is in `modeset`, a set
    /// of the bits `1 << mode` of `NoValue`, `Builtin` and `TypExpr`.
    pub fn exclude(&mut self, x: &mut Operand, modeset: usize) {
        if modeset & (1 << x.mode as usize) == 0 {
            return;
        }
        let msg = match x.mode {
            Mode::NoValue if modeset & (1 << Mode::TypExpr as usize) != 0 => "used as value",
            Mode::NoValue => "used as value or type",
            Mode::Builtin => "must be called",
            _ => "is not an expression",
        };
        self.error(x.pos(), format!("{} {msg}", self.os(x)));
        x.invalidate();
    }

    /// Reports an error and invalidates `x` if it describes a tuple.
    pub fn single_value(&mut self, x: &mut Operand) {
        if x.mode == Mode::Value && matches!(self.ty(x.typ), Type::Tuple(_)) {
            self.error(x.pos(), format!("multiple-value {} in single-value context", self.os(x)));
            x.invalidate();
        }
    }
}

/// "1st what", "2nd what" and so on.
pub fn nth(n: usize, what: &str) -> String {
    let ext = match n {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    };
    format!("{n}{ext} {what}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constant::{make_float_literal as float, make_imag_literal as imag, make_int_literal as int};

    #[test]
    fn keys_of_equal_values() {
        let one = key_val(&int("1"));
        assert_eq!(one, Some(KeyVal::Int(1)));
        assert_eq!(key_val(&float("1.0")), one);
        assert_eq!(key_val(&constant::binary_op(&float("1.0"), BinOp::Add, &imag("0i"))), one);
        assert_eq!(key_val(&int("0xffffffffffffffff")), Some(KeyVal::Int(u64::MAX.into())));
        assert_eq!(key_val(&int("0x1ffffffffffffffff")), None);
        assert_ne!(key_val(&float("0.5")), key_val(&imag("0.5i")));
        assert_ne!(key_val(&Const::str(b"1")), one);
    }

    #[test]
    fn ordinals() {
        assert_eq!([1, 2, 3, 4, 11].map(|n| nth(n, "x")), ["1st x", "2nd x", "3rd x", "4th x", "11th x"]);
    }
}
