//! Port of types2/operand.go.

use crate::types::*;
use crate::universe::PREDECLARED_FUNCS;

fn mode_string(m: Mode) -> &'static str {
    match m {
        Mode::Invalid => "invalid operand",
        Mode::NoValue => "no value",
        Mode::Builtin => "built-in",
        Mode::TypExpr => "type",
        Mode::Constant => "constant",
        Mode::Variable => "variable",
        Mode::MapIndex => "map index expression",
        Mode::Value => "value",
        Mode::NilValue => "nil",
        Mode::CommaOk => "comma, ok expression",
        Mode::CommaErr => "comma, error expression",
        Mode::CgoFunc => "cgo function",
    }
}

/// Adds `msg` in front of the cause found so far.
pub(crate) fn wrap_cause(cause: &mut String, msg: String) {
    *cause = if cause.is_empty() { msg } else { format!("{msg}\n\t{cause}") };
}

impl Checker {
    /// The kind of a composite type, or empty for a basic type.
    pub fn composite_kind(&mut self, typ: Ty) -> String {
        let u = self.underlying(typ);
        self.kind_string(u).into()
    }
    fn kind_string(&self, under: Ty) -> &'static str {
        match self.ty(under) {
            Type::Array { .. } => "array",
            Type::Slice(_) => "slice",
            Type::Struct { .. } => "struct",
            Type::Pointer(_) => "pointer",
            Type::Signature(_) => "func",
            Type::Interface(_) => "interface",
            Type::Map { .. } => "map",
            Type::Chan { .. } => "chan",
            Type::Tuple(_) => "tuple",
            Type::Union(_) => "union",
            _ => "",
        }
    }

    /// The underlying type as far as it is known, without computing anything:
    /// messages are formatted while the checker is borrowed. An instance that
    /// is not expanded yet gives the underlying type of its origin, which is
    /// of the same kind.
    fn peek_underlying(&self, mut t: Ty) -> Ty {
        // Invalid programs may contain cycles.
        for _ in 0..100 {
            t = match self.ty(t) {
                Type::Alias(a) if a.actual.is_some() => a.actual,
                Type::Alias(a) => a.from_rhs,
                Type::Named(n) if n.underlying.is_some() => n.underlying,
                Type::Named(Named { inst: Some(inst), .. }) => inst.orig,
                Type::Named(n) => n.from_rhs,
                _ => return t,
            };
        }
        Ty::NIL
    }

    /// Describes an operand in messages (`%s` of an operand):
    /// `<expr> (<untyped kind> <mode> <value> of type <type>)`
    pub fn os(&self, x: &Operand) -> String {
        if x.mode == Mode::NilValue {
            return match self.ty(x.typ) {
                Type::Nil | Type::Basic(BasicKind::Invalid, _) => "nil (with invalid type)".into(),
                Type::Basic(BasicKind::UntypedNil, _) => "nil".into(),
                _ => format!("nil (of type {})", self.ts(x.typ)),
            };
        }

        let val = || x.val.as_ref().map_or("unknown".into(), |v| v.to_string());
        let expr = match (x.expr, x.mode) {
            (Some(e), _) => self.es(e),
            (None, Mode::Builtin) => PREDECLARED_FUNCS[x.id as usize].name.into(),
            (None, Mode::TypExpr) => self.ts(x.typ),
            (None, Mode::Constant) => val(),
            _ => String::new(),
        };
        let mut s = String::new();

        let mut has_type = false;
        if !matches!(x.mode, Mode::Invalid | Mode::NoValue | Mode::Builtin | Mode::TypExpr) && x.typ.is_some() {
            match self.ty(x.typ) {
                Type::Basic(k, name) if k.info() & IS_UNTYPED != 0 => {
                    s.push_str(name);
                    s.push(' ');
                }
                _ => has_type = true,
            }
        }

        s.push_str(mode_string(x.mode));
        if x.mode == Mode::Constant {
            let v = val();
            if v != expr {
                s.push(' ');
                s.push_str(&v);
            }
        }
        if has_type {
            s.push_str(&self.operand_type_string(x.typ));
        }

        if expr.is_empty() { s } else { format!("{expr} ({s})") }
    }

    fn operand_type_string(&self, typ: Ty) -> String {
        if matches!(self.ty(typ), Type::Basic(BasicKind::Invalid, _)) {
            return " with invalid type".into();
        }
        let actual = self.skip_alias(typ);
        let mut desc = String::new();
        let generic = match (self.ty(typ), self.ty(actual)) {
            (Type::Alias(a), _) if !a.tparams.is_empty() && a.targs.is_empty() => true,
            (_, Type::Named(n)) => n.inst.is_none() && !n.tparams.is_empty(),
            _ => false,
        };
        if generic {
            desc.push_str("generic ");
        }
        // Describe the structure of a declared type, or the constraint of a type parameter.
        if let Type::TypeParam(p) = self.ty(actual) {
            let mut s = format!(" of {desc}type {} constrained by {}", self.ts(typ), self.ts(p.bound));
            // Say so if the type set is known to be empty.
            if let Type::Interface(Interface { tset: Some(tset), .. }) = self.ty(self.peek_underlying(p.bound)) {
                if tset.terms.is_empty() {
                    s.push_str(" with empty type set");
                }
            }
            return s;
        }
        if matches!(self.ty(typ), Type::Alias(_) | Type::Named(_)) {
            let u = self.peek_underlying(typ);
            let what = match self.ty(u) {
                Type::Basic(_, name) => name,
                _ => self.kind_string(u),
            };
            if !what.is_empty() {
                desc.push_str(what);
                desc.push(' ');
            }
        }
        format!(" of {desc}type {}", self.ts(typ))
    }

    /// `x.isNil()`: is this the untyped nil value?
    pub fn operand_is_nil(&self, x: &Operand) -> bool {
        x.mode == Mode::NilValue
    }

    /// `x.assignableTo(check, T, cause)`
    pub fn assignable_to(&mut self, x: &Operand, t: Ty, cause: &mut String) -> bool {
        if !x.is_valid() || !self.is_valid(t) {
            return true; // avoid spurious errors
        }

        let orig_t = t;
        let v = self.unalias(x.typ);
        let t = self.unalias(t);

        if self.identical(v, t) {
            return true;
        }

        let vu = self.underlying(v);
        let tu = self.underlying(t);
        let v_is_param = matches!(self.ty(v), Type::TypeParam(_));
        let t_is_param = matches!(self.ty(t), Type::TypeParam(_));

        // x is an untyped value representable by a value of type T.
        if self.is_untyped(vu) {
            if t_is_param {
                // It must be representable by each specific type of T. The
                // underlying type of untyped values doesn't change, so tilde
                // terms need no special treatment.
                for (t, _) in self.typeset(t) {
                    if t.is_nil() || !self.implicitly_convertible(x, t) {
                        return false;
                    }
                }
                return true;
            }
            return self.implicitly_convertible(x, t);
        }
        // Vu is typed.

        // V and T have identical underlying types, at least one of them is
        // not a named type, and neither is a type parameter.
        if self.identical(vu, tu) && (!self.has_name(v) || !self.has_name(t)) && !v_is_param && !t_is_param {
            return true;
        }

        // T is an interface type, but not a type parameter, and V implements T.
        // Pointers to interfaces are included for the sake of the error cause.
        if matches!(self.ty(tu), Type::Interface(_)) && !t_is_param || self.is_interface_ptr(tu) {
            if self.implements(v, t, false, cause) {
                return true;
            }
            // If V is a type parameter it may still be assignable.
            if !v_is_param {
                return false;
            }
            cause.clear();
        }

        // If V is an interface, check if a missing type assertion is the problem.
        if matches!(self.ty(vu), Type::Interface(_)) && !v_is_param && self.implements(t, v, false, &mut String::new()) {
            *cause = "need type assertion".into();
            return false;
        }

        // x is a bidirectional channel value, T is a channel type, their
        // element types are identical, and one of V or T is not a named type.
        if let (&Type::Chan { dir: dyigo_syntax::ast::ChanDir::Both, elem: ve }, &Type::Chan { elem: te, .. }) = (self.ty(vu), self.ty(tu)) {
            if self.identical(ve, te) {
                return !self.has_name(v) || !self.has_name(t);
            }
        }

        // x's type V is not a named type and T is a type parameter, and x is
        // assignable to each specific type in T's type set.
        if t_is_param && !self.has_name(v) {
            for (ti, _) in self.typeset(t) {
                if ti.is_nil() {
                    return false; // no specific types
                }
                if !self.assignable_to(x, ti, cause) {
                    wrap_cause(cause, format!("cannot assign {} to {} (in {})", self.ts(x.typ), self.ts(ti), self.ts(t)));
                    return false;
                }
            }
            return true;
        }

        // x's type V is a type parameter and T is not a named type, and values
        // of each specific type in V's type set are assignable to T.
        if v_is_param && !self.has_name(t) {
            let mut x = x.clone();
            for (vi, _) in self.typeset(v) {
                if vi.is_nil() {
                    return false; // no specific types
                }
                x.typ = vi;
                if !self.assignable_to(&x, t, cause) {
                    wrap_cause(cause, format!("cannot assign {} (in {}) to {}", self.ts(vi), self.ts(v), self.ts(orig_t)));
                    return false;
                }
            }
            return true;
        }

        false
    }

    /// `implicit_type_and_value` without the result.
    fn implicitly_convertible(&mut self, x: &Operand, t: Ty) -> bool {
        self.implicit_type_and_value(&mut x.clone(), t).is_ok_and(|(t, _)| t.is_some())
    }
}
