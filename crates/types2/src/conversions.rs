//! Port of types2/conversions.go.

use crate::constant::{self as constant, Const};
use crate::operand::wrap_cause;
use crate::types::*;
use crate::version::{GO1_17, GO1_20};

impl Checker {
    /// The value of constant `x` converted to the constant type `t`, if possible.
    fn const_convertible_to(&mut self, x: &Operand, t: Ty) -> Option<Const> {
        let u = self.underlying(t);
        let Type::Basic(kind, _) = *self.ty(u) else { return None };
        let val = x.val.as_ref().unwrap_or(&Const::Unknown);
        if let Some(v) = self.representable_const(val, kind) {
            return Some(v);
        }
        if self.is_integer(x.typ) && kind.info() & IS_STRING != 0 {
            let code = constant::uint64_val(val).and_then(|i| char::from_u32(u32::try_from(i).ok()?));
            let mut buf = [0; 4];
            return Some(Const::str(code.unwrap_or(char::REPLACEMENT_CHARACTER).encode_utf8(&mut buf).as_bytes()));
        }
        None
    }

    /// Type-checks the conversion T(x). The result is in `x`.
    pub fn conversion(&mut self, x: &mut Operand, t: Ty) {
        let const_arg = x.mode == Mode::Constant;
        let const_type = self.is_const_type(t);

        let mut ok = false;
        let mut cause = String::new();
        if const_arg && const_type {
            // constant conversion
            match self.const_convertible_to(x, t) {
                Some(v) => {
                    x.val = Some(v);
                    ok = true;
                }
                None if self.is_integer(t) => {
                    // Like the oracle, show an integral value as an integer in errors.
                    if let Some(i @ Const::Int(_)) = x.val.as_ref().map(constant::to_int) {
                        x.val = Some(i);
                    }
                    // Between integer types the only reason can be an overflow.
                    if self.is_integer(x.typ) {
                        let val = x.val.as_ref().unwrap_or(&Const::Unknown);
                        self.error(x.pos(), format!("constant {val} overflows {}", self.ts(t)));
                        x.invalidate();
                        return;
                    }
                }
                None => {}
            }
        } else if const_arg && self.is_type_param(t) {
            // x must be convertible to each specific type in the type set of
            // T. If there are none, constant x cannot be converted.
            let x0 = x.clone();
            ok = self.under_is(t, &mut |c, u| {
                if u.is_nil() {
                    cause = format!("{} does not contain specific types", c.ts(t));
                    return false;
                }
                if c.is_string(x0.typ) && c.is_bytes_or_runes(u) {
                    return true;
                }
                if c.const_convertible_to(&x0, u).is_some() {
                    return true;
                }
                cause = if c.is_integer(x0.typ) && c.is_integer(u) {
                    let val = x0.val.as_ref().unwrap_or(&Const::Unknown);
                    format!("constant {val} overflows {} (in {})", c.ts(u), c.ts(t))
                } else {
                    format!("cannot convert {} to type {} (in {})", c.os(&x0), c.ts(u), c.ts(t))
                };
                false
            });
            x.mode = Mode::Value; // type parameters are not constants
        } else if self.convertible_to(x, t, &mut cause) {
            // non-constant conversion
            ok = true;
            x.mode = Mode::Value;
        }

        if !ok {
            let mut msg = format!("cannot convert {} to type {}", self.os(x), self.ts(t));
            if !cause.is_empty() {
                msg.push_str(": ");
                msg.push_str(&cause);
            }
            self.error(x.pos(), msg);
            x.invalidate();
            return;
        }

        // The conversion argument types are final. For untyped values the
        // conversion provides the type.
        if self.is_untyped(x.typ) {
            let mut final_ = t;
            if x.typ == BasicKind::UntypedNil.ty() {
                // ok
            } else if self.is_non_type_param_interface(t) || const_arg && !const_type {
                // Interfaces and other non-constant types: []byte("foo") should
                // report string, not []byte, for the constant "foo".
                final_ = self.default_type(x.typ);
            } else if x.mode == Mode::Constant && self.is_integer(x.typ) && self.all_string(t) {
                // Keep the type of an integer converted to a string.
                final_ = x.typ;
            }
            if let Some(e) = x.expr {
                self.update_expr_type(e, final_, true);
            }
        }

        x.typ = t;
    }

    /// `x.convertibleTo(check, T, cause)`
    pub fn convertible_to(&mut self, x: &Operand, t: Ty, cause: &mut String) -> bool {
        // "x is assignable to T"
        if self.assignable_to(x, t, cause) {
            return true;
        }

        let orig_t = t;
        let v = self.unalias(x.typ);
        let t = self.unalias(t);
        let vu = self.underlying(v);
        let tu = self.underlying(t);
        let v_is_param = matches!(self.ty(v), Type::TypeParam(_));
        let t_is_param = matches!(self.ty(t), Type::TypeParam(_));

        // "V and T have identical underlying types if tags are ignored
        // and V and T are not type parameters"
        if !v_is_param && !t_is_param && self.identical_ignore_tags(vu, tu) {
            return true;
        }

        // "V and T are unnamed pointer types and their pointer base types
        // have identical underlying types if tags are ignored
        // and their pointer base types are not type parameters"
        if let (&Type::Pointer(vb), &Type::Pointer(tb)) = (self.ty(v), self.ty(t)) {
            let (vbu, tbu) = (self.underlying(vb), self.underlying(tb));
            if self.identical_ignore_tags(vbu, tbu) && !self.is_type_param(vb) && !self.is_type_param(tb) {
                return true;
            }
        }

        // "V and T are both integer or floating point types"
        if self.is_integer_or_float(vu) && self.is_integer_or_float(tu) {
            return true;
        }
        // "V and T are both complex types"
        if self.is_complex(vu) && self.is_complex(tu) {
            return true;
        }
        // "V is an integer or a slice of bytes or runes and T is a string type"
        if (self.is_integer(vu) || self.is_bytes_or_runes(vu)) && self.is_string(tu) {
            return true;
        }
        // "V is a string and T is a slice of bytes or runes"
        if self.is_string(vu) && self.is_bytes_or_runes(tu) {
            return true;
        }

        // package unsafe:
        // "any pointer or value of underlying type uintptr can be converted into a unsafe.Pointer"
        if (self.is_pointer(vu) || self.is_uintptr(vu)) && self.is_unsafe_pointer(tu) {
            return true;
        }
        // "and vice versa"
        if self.is_unsafe_pointer(vu) && (self.is_pointer(tu) || self.is_uintptr(tu)) {
            return true;
        }

        // "V is a slice, T is an array or pointer-to-array type,
        // and the slice and array types have identical element types."
        if let Type::Slice(ve) = *self.ty(vu) {
            match *self.ty(tu) {
                Type::Array { elem, .. } => {
                    if self.identical(ve, elem) {
                        if self.allow_version(GO1_20) {
                            return true;
                        }
                        *cause = "conversion of slice to array requires go1.20 or later".into();
                        return false;
                    }
                }
                Type::Pointer(base) => {
                    let a = self.underlying(base);
                    if let Type::Array { elem, .. } = *self.ty(a) {
                        if self.identical(ve, elem) {
                            if self.allow_version(GO1_17) {
                                return true;
                            }
                            *cause = "conversion of slice to array pointer requires go1.17 or later".into();
                            return false;
                        }
                    }
                }
                _ => {}
            }
        }

        // Generic cases with specific type terms. Generic operands cannot be
        // constants, so x.val doesn't matter.
        if v_is_param {
            let mut x = x.clone();
            for (vi, _) in self.typeset(v) {
                if vi.is_nil() {
                    return false; // no specific types
                }
                x.typ = vi;
                if !t_is_param {
                    if !self.convertible_to(&x, t, cause) {
                        wrap_cause(cause, format!("cannot convert {} (in {}) to type {}", self.ts(vi), self.ts(v), self.ts(orig_t)));
                        return false;
                    }
                    continue;
                }
                for (ti, _) in self.typeset(t) {
                    if ti.is_nil() {
                        return false; // no specific types
                    }
                    if !self.convertible_to(&x, ti, cause) {
                        let msg = format!("cannot convert {} (in {}) to type {} (in {})", self.ts(vi), self.ts(v), self.ts(ti), self.ts(t));
                        wrap_cause(cause, msg);
                        return false;
                    }
                }
            }
            return true;
        }
        if t_is_param {
            for (ti, _) in self.typeset(t) {
                if ti.is_nil() {
                    return false; // no specific types
                }
                if !self.convertible_to(x, ti, cause) {
                    wrap_cause(cause, format!("cannot convert {} to type {} (in {})", self.ts(x.typ), self.ts(ti), self.ts(t)));
                    return false;
                }
            }
            return true;
        }

        false
    }

    fn basic_kind(&mut self, typ: Ty) -> Option<BasicKind> {
        let u = self.underlying(typ);
        match self.ty(u) {
            Type::Basic(k, _) => Some(*k),
            _ => None,
        }
    }
    pub fn is_uintptr(&mut self, typ: Ty) -> bool {
        self.basic_kind(typ) == Some(BasicKind::Uintptr)
    }
    pub fn is_unsafe_pointer(&mut self, typ: Ty) -> bool {
        self.basic_kind(typ) == Some(BasicKind::UnsafePointer)
    }
    pub fn is_pointer(&mut self, typ: Ty) -> bool {
        let u = self.underlying(typ);
        matches!(self.ty(u), Type::Pointer(_))
    }
    pub fn is_bytes_or_runes(&mut self, typ: Ty) -> bool {
        let u = self.underlying(typ);
        let Type::Slice(elem) = *self.ty(u) else { return false };
        matches!(self.basic_kind(elem), Some(BasicKind::Uint8 | BasicKind::Int32))
    }
}
