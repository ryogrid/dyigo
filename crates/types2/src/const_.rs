//! Port of types2/const.go: representability of constants.

use crate::constant::{self as constant, Const, Kind};
use crate::expr::ConvError;
use crate::types::*;
use dyigo_syntax::ast::BinOp;
use dyigo_syntax::Pos;
use num_bigint::BigInt;
use num_traits::{One, Zero};

/// Longest string constant (cmd/internal/obj.MaxSymSize).
const MAX_STRING_LEN: i64 = 2_000_000_000;

impl Checker {
    /// Checks that the constant `x` is representable by its type, or does not
    /// become arbitrarily large if it is untyped.
    pub fn overflow(&mut self, x: &mut Operand, op_pos: Pos) {
        assert_eq!(x.mode, Mode::Constant);
        let val = x.val.clone().unwrap_or(Const::Unknown);
        if val.is_unknown() {
            self.error(op_pos, "constant result is not representable");
            return;
        }

        // Typed constants must be representable after each operation.
        if self.is_typed(x.typ) {
            let u = self.underlying(x.typ);
            self.representable(x, u);
            return;
        }

        // Untyped integer values must not grow arbitrarily.
        const PREC: u64 = 512;
        if val.kind() == Kind::Int && constant::bit_len(&val) > PREC {
            let mut op = x.expr.map_or(String::new(), |e| self.op_name(e));
            if !op.is_empty() {
                op.push(' ');
            }
            self.error(op_pos, format!("constant {op}overflow"));
            x.val = Some(Const::Unknown);
            return;
        }

        if val.kind() == Kind::String && self.string_too_long(constant::string_len(&val), op_pos) {
            x.val = Some(Const::Unknown);
        }
    }

    /// Reports an error if a constant string of `len` bytes is too long. For a
    /// concatenation this can be called before building the string.
    pub(crate) fn string_too_long(&mut self, len: i64, op_pos: Pos) -> bool {
        if len > MAX_STRING_LEN {
            self.error(op_pos, format!("constant string too long ({len} bytes > {MAX_STRING_LEN} bytes)"));
        }
        len > MAX_STRING_LEN
    }

    /// `None` if `x` overflows.
    pub fn round_float32(&self, x: &Const) -> Option<Const> {
        let f = constant::float32_val(x);
        f.is_finite().then(|| constant::make_float64(f as f64))
    }
    /// `None` if `x` overflows.
    pub fn round_float64(&self, x: &Const) -> Option<Const> {
        let f = constant::float64_val(x);
        f.is_finite().then(|| constant::make_float64(f))
    }

    /// `representableConst`: the value rounded to the type, if representable.
    /// For integer types the result is an Int. Other values are unchanged.
    pub fn representable_const(&self, x: &Const, typ: BasicKind) -> Option<Const> {
        use BasicKind::*;
        if x.is_unknown() {
            return Some(Const::Unknown); // avoid follow-up errors
        }
        let same = || x.clone();
        match typ.info() & !IS_UNTYPED {
            IS_BOOLEAN => (x.kind() == Kind::Bool).then(same),
            IS_STRING => (x.kind() == Kind::String).then(same),
            IS_FLOAT => {
                let f = constant::to_float(x);
                match typ {
                    _ if f.is_unknown() => None,
                    Float32 => self.round_float32(&f),
                    Float64 => self.round_float64(&f),
                    _ => Some(same()),
                }
            }
            IS_COMPLEX => {
                let c = constant::to_complex(x);
                if c.is_unknown() {
                    return None;
                }
                let (re, im) = (constant::real(&c), constant::imag(&c));
                let (re, im) = match typ {
                    Complex64 => (self.round_float32(&re)?, self.round_float32(&im)?),
                    Complex128 => (self.round_float64(&re)?, self.round_float64(&im)?),
                    _ => return Some(same()),
                };
                Some(constant::binary_op(&re, BinOp::Add, &constant::make_imag(&im)))
            }
            0 => None,
            _ => {
                // integer types
                let Const::Int(i) = constant::to_int(x) else { return None };
                let bits = match typ {
                    UntypedInt | UntypedRune => return Some(Const::Int(i)),
                    Int8 | Uint8 => 8,
                    Int16 | Uint16 => 16,
                    Int32 | Uint32 => 32,
                    _ => 64,
                };
                let (min, max): (BigInt, BigInt) = if typ.info() & IS_UNSIGNED != 0 {
                    (BigInt::zero(), BigInt::one() << bits)
                } else {
                    let limit: BigInt = BigInt::one() << (bits - 1);
                    (-&limit, limit)
                };
                (min <= i && i < max).then_some(Const::Int(i))
            }
        }
    }

    /// Checks that a constant operand is representable in the basic type `typ`.
    pub fn representable(&mut self, x: &mut Operand, typ: Ty) {
        match self.representation(x, typ) {
            Ok(v) => x.val = Some(v),
            Err(code) => {
                self.invalid_conversion(code, x, typ);
                x.invalidate();
            }
        }
    }

    /// The value of the constant operand `x` as a value of the basic type `typ`.
    pub(crate) fn representation(&mut self, x: &Operand, typ: Ty) -> Result<Const, ConvError> {
        assert_eq!(x.mode, Mode::Constant);
        let Type::Basic(kind, _) = *self.ty(typ) else { return Err(ConvError::Other) };
        let val = x.val.as_ref().unwrap_or(&Const::Unknown);
        if let Some(v) = self.representable_const(val, kind) {
            return Ok(v);
        }
        Err(if !self.is_numeric(x.typ) || !self.is_numeric(typ) {
            ConvError::Other
        } else if !self.is_integer(x.typ) && self.is_integer(typ) {
            ConvError::Truncated
        } else {
            ConvError::Overflow
        })
    }

    fn invalid_conversion(&mut self, code: ConvError, x: &Operand, target: Ty) {
        let (x, pos, t) = (self.os(x), x.pos(), self.ts(target));
        let msg = match code {
            ConvError::Truncated => format!("{x} truncated to {t}"),
            ConvError::Overflow => format!("{x} overflows {t}"),
            ConvError::Other => format!("cannot convert {x} to type {t}"),
        };
        self.error(pos, msg);
    }

    /// Attempts to set the type of an untyped value to the target type.
    pub fn convert_untyped(&mut self, x: &mut Operand, target: Ty) {
        match self.implicit_type_and_value(x, target) {
            Err(code) => {
                let t = if self.is_type_param(target) { target } else { self.safe_underlying(target) };
                self.invalid_conversion(code, x, t);
                x.invalidate();
            }
            Ok((new_type, val)) => {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constant::{make_float_literal, make_imag_literal, make_int_literal};
    use std::rc::Rc;

    fn checker() -> Checker {
        Checker::new(Config::default(), Rc::default())
    }

    #[test]
    fn integers() {
        let c = checker();
        for (lit, kind, ok) in [
            ("127", BasicKind::Int8, true), ("128", BasicKind::Int8, false), ("255", BasicKind::Uint8, true), ("256", BasicKind::Uint8, false),
            ("9223372036854775807", BasicKind::Int, true), ("9223372036854775808", BasicKind::Int, false),
            ("18446744073709551615", BasicKind::Uintptr, true), ("18446744073709551616", BasicKind::Uint64, false),
            ("99999999999999999999999999", BasicKind::UntypedInt, true),
        ] {
            assert_eq!(c.representable_const(&make_int_literal(lit), kind).is_some(), ok, "{lit} {kind:?}");
        }
        assert!(c.representable_const(&Const::int(-1), BasicKind::Uint).is_none());
        assert!(c.representable_const(&Const::int(-128), BasicKind::Int8).is_some());
        // Integer values of other kinds become Ints.
        assert_eq!(c.representable_const(&make_float_literal("1e3"), BasicKind::Int), Some(Const::int(1000)));
        assert_eq!(c.representable_const(&make_float_literal("1.5"), BasicKind::Int), None);
        assert_eq!(c.representable_const(&Const::str(b"x"), BasicKind::Int), None);
    }

    #[test]
    fn floats() {
        let c = checker();
        let tenth = make_float_literal("0.1");
        assert_eq!(c.representable_const(&tenth, BasicKind::UntypedFloat), Some(tenth.clone()));
        assert_eq!(c.representable_const(&tenth, BasicKind::Float64), Some(constant::make_float64(0.1)));
        assert_eq!(c.representable_const(&tenth, BasicKind::Float32), Some(constant::make_float64(0.1f32 as f64)));
        assert_eq!(c.representable_const(&make_float_literal("1e39"), BasicKind::Float32), None);
        assert_eq!(c.representable_const(&make_float_literal("1e309"), BasicKind::Float64), None);
        let z = c.representable_const(&make_imag_literal("0.1i"), BasicKind::Complex64).unwrap();
        assert_eq!(constant::imag(&z), constant::make_float64(0.1f32 as f64));
        assert_eq!(c.representable_const(&make_imag_literal("1e39i"), BasicKind::Complex64), None);
    }

    #[test]
    fn others() {
        let c = checker();
        let s = Const::str(b"x");
        assert_eq!(c.representable_const(&s, BasicKind::String), Some(s.clone()));
        assert_eq!(c.representable_const(&s, BasicKind::Bool), None);
        assert_eq!(c.representable_const(&s, BasicKind::UnsafePointer), None);
        assert_eq!(c.representable_const(&Const::int(1), BasicKind::String), None);
        assert!(c.representable_const(&Const::Unknown, BasicKind::String).is_some());
    }
}
