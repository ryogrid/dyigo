//! Port of types2/typexpr.go: identifiers and type expressions.

use crate::check::{expr_name, refs};
use crate::constant::Const;
use crate::types::*;
use crate::version::GO1_18;
use dyigo_syntax::ast::*;

/// Is `s` an identifier? Names made up by the parser after errors are not.
pub fn is_valid_name(s: &str) -> bool {
    s.chars().enumerate().all(|(i, c)| c.is_alphabetic() || c == '_' || i > 0 && c.is_numeric())
}

impl Checker {
    /// `objectKind`
    pub fn object_kind(&self, o: ObjId) -> &'static str {
        let obj = self.obj(o);
        match &obj.kind {
            ObjKind::PkgName { .. } => "package name",
            ObjKind::Const { .. } => "constant",
            ObjKind::TypeName if self.is_alias(o) => "type alias",
            ObjKind::TypeName if matches!(self.ty(obj.typ), Type::TypeParam(_)) => "type parameter",
            ObjKind::TypeName => "defined type",
            ObjKind::Var { kind, .. } => match kind {
                VarKind::PackageVar => "package-level variable",
                VarKind::LocalVar => "local variable",
                VarKind::RecvVar => "receiver",
                VarKind::ParamVar => "parameter",
                VarKind::ResultVar => "result variable",
                VarKind::FieldVar => "struct field",
            },
            ObjKind::Func { .. } => match self.ty(obj.typ) {
                Type::Signature(s) if s.recv.is_some() => "method",
                _ => "function",
            },
            ObjKind::Label { .. } => "label",
            ObjKind::Builtin(_) => "built-in function",
            ObjKind::Nil => "untyped nil",
        }
    }

    /// Sets `x` to the value or type of the identifier `e`, or invalidates it.
    /// If `want_type` is set, `e` is expected to denote a type.
    pub fn ident(&mut self, x: &mut Operand, e: E, want_type: bool) {
        x.invalidate();
        x.expr = Some(e);
        let name = expr_name(e).expect("not an identifier");

        let (scope, obj) = self.lookup_scope(name);
        if obj.is_nil() {
            if name == "_" {
                self.error(e.pos, "cannot use _ as value or type");
            } else if is_valid_name(name) {
                self.error(e.pos, format!("undefined: {name}"));
            }
            return;
        }
        if scope == self.universe
            && matches!(name, "any" | "comparable")
            && !self.verify_version(e.pos, GO1_18, &format!("predeclared {name}"))
        {
            return; // avoid follow-on errors
        }
        self.record_use_at(e.pos, obj);

        let pkg = self.obj(obj).pkg;
        let got_type = self.is_type_name(obj);
        if !got_type && want_type {
            self.error(e.pos, format!("{} ({}) is not a type", self.obj(obj).name, self.object_kind(obj)));
            // Avoid an error about an unused variable.
            if self.is_var(obj) && pkg == self.pkg {
                self.used_vars.insert(obj);
            }
            return;
        }

        // A type name with known type is only checked again if a type is wanted,
        // since that may find a cycle. Otherwise the caller's "not a type" error
        // is more informative than a cycle error (go.dev/issue/25790).
        if self.obj_type(obj).is_nil() || got_type && want_type && pkg == self.pkg {
            self.obj_decl(obj);
        }
        let typ = self.obj_type(obj);
        assert!(typ.is_some());

        // The object may have been dot-imported.
        if let Some(&p) = self.dot_import_map.get(&(scope, self.name(obj))) {
            self.used_pkg_names.insert(p);
        }

        match self.obj(obj).kind.clone() {
            ObjKind::PkgName { .. } => {
                self.error(e.pos, format!("use of package {} not in selector", self.obj(obj).name));
                return;
            }
            ObjKind::Const { val } => {
                self.add_decl_dep(obj);
                if !self.is_valid(typ) {
                    return;
                }
                if scope == self.universe && name == "iota" {
                    let Some(iota) = self.env.iota.clone() else {
                        self.error(e.pos, "cannot use iota outside constant declaration");
                        return;
                    };
                    x.val = Some(iota);
                } else {
                    x.val = val;
                }
                x.mode = Mode::Constant;
            }
            ObjKind::TypeName => x.mode = Mode::TypExpr,
            ObjKind::Var { .. } => {
                if pkg == self.pkg {
                    self.used_vars.insert(obj);
                }
                self.add_decl_dep(obj);
                if !self.is_valid(typ) {
                    return;
                }
                x.mode = Mode::Variable;
            }
            ObjKind::Func { .. } => {
                self.add_decl_dep(obj);
                x.mode = Mode::Value;
            }
            ObjKind::Builtin(id) => {
                x.id = id;
                x.mode = Mode::Builtin;
            }
            ObjKind::Nil => x.mode = Mode::NilValue,
            ObjKind::Label { .. } => unreachable!("label in scope"),
        }
        x.typ = typ;
    }

    /// The type denoted by `e`, or the invalid type. It must not be an
    /// uninstantiated generic type.
    pub fn typ(&mut self, e: E) -> Ty {
        self.declared_type(e, ObjId::NIL)
    }

    /// Like `typ`, but the type must not be a constraint interface either.
    pub fn var_type(&mut self, e: E) -> Ty {
        let typ = self.declared_type(e, ObjId::NIL);
        self.valid_var_type(e, typ);
        typ
    }

    /// Reports an error if `typ` is a constraint interface.
    pub fn valid_var_type(&mut self, e: E, typ: Ty) {
        if self.is_type_param(typ) {
            return;
        }
        // The type may be part of an interface that is not complete yet.
        self.later(move |c| {
            let t = c.underlying(typ);
            if !matches!(c.ty(t), Type::Interface(_)) {
                return;
            }
            let pos = e.start();
            let tset = c.compute_interface_type_set(pos, t);
            if !c.tset_is_method_set(&tset) {
                let why = if tset.comparable { "is (or embeds) comparable" } else { "contains type constraints" };
                c.soft_error(pos, format!("cannot use type {} outside a type constraint: interface {why}", c.ts(typ)));
            }
        });
    }

    /// Like `typ`. If `def` is not NIL, `e` is the right side of its declaration.
    pub fn declared_type(&mut self, e: E, def: ObjId) -> Ty {
        let mut typ = self.typ_internal(e, def);
        if self.is_generic(typ) {
            self.error(e.start(), format!("cannot use generic type {} without instantiation", self.ts(typ)));
            typ = INVALID;
        }
        self.record_type(e, Mode::TypExpr, typ);
        typ
    }

    /// Like `typ`, but the type must be generic. `cause` is set if the type is
    /// valid but not generic, which is not reported here.
    pub fn generic_type(&mut self, e: E, cause: &mut String) -> Ty {
        let mut typ = self.typ_internal(e, ObjId::NIL);
        if self.is_valid(typ) && !self.is_generic(typ) {
            *cause = format!("{} is not a generic type", self.ts(typ));
            typ = INVALID;
        }
        self.record_type(e, Mode::TypExpr, typ);
        typ
    }

    fn typ_internal(&mut self, e0: E, def: ObjId) -> Ty {
        match &e0.kind {
            ExprKind::Bad => INVALID, // reported before
            ExprKind::Ident(_) | ExprKind::Selector(..) => {
                let mut x = Operand::default();
                if matches!(e0.kind, ExprKind::Ident(_)) {
                    self.ident(&mut x, e0, true);
                } else {
                    self.selector(&mut x, e0, true);
                }
                match x.mode {
                    Mode::TypExpr => return x.typ,
                    Mode::Invalid => {} // reported before
                    Mode::NoValue => self.error(x.pos(), format!("{} used as type", self.os(&x))),
                    _ => self.error(x.pos(), format!("{} is not a type", self.os(&x))),
                }
                INVALID
            }
            ExprKind::Index(x, args) => {
                self.verify_version(e0.start(), GO1_18, "type instantiation");
                self.instantiated_type(x, &refs(args))
            }
            // Generic types must be instantiated inside the parentheses.
            ExprKind::Paren(x) => self.declared_type(x, def),
            ExprKind::ArrayType(len, elem) => {
                let len = match len {
                    ArrayLen::Expr(e) => self.array_length(e),
                    ArrayLen::Auto => {
                        self.error(e0.start(), "invalid use of [...] array (outside a composite literal)");
                        -1
                    }
                };
                let elem = self.var_type(elem);
                if len < 0 { INVALID } else { self.new_array(elem, len) }
            }
            ExprKind::SliceType(elem) => {
                let elem = self.var_type(elem);
                self.new_slice(elem)
            }
            ExprKind::StructType(fields) => self.struct_type(fields),
            ExprKind::Star(x) => {
                let base = self.var_type(x);
                // Dereferencing a pointer to an invalid type would only lead to
                // follow-on errors (go.dev/issue/49005).
                if self.is_valid(base) { self.new_pointer(base) } else { INVALID }
            }
            ExprKind::FuncType(f) => {
                let sig = self.new_signature(Signature::default());
                self.func_type(sig, None, &[], f);
                sig
            }
            ExprKind::InterfaceType(_) => {
                let t = self.new_interface();
                self.interface_type(t, e0, def);
                t
            }
            ExprKind::MapType(k, elem) => {
                let key = self.var_type(k);
                let elem = self.var_type(elem);
                // Needs complete types (go.dev/issue/6667).
                self.later(move |c| {
                    if !c.comparable(key) {
                        let why = if c.is_type_param(key) { " (missing comparable constraint)" } else { "" };
                        c.error(k.start(), format!("invalid map key type {}{why}", c.ts(key)));
                    }
                });
                self.new_map(key, elem)
            }
            ExprKind::ChanType(dir, elem) => {
                let elem = self.var_type(elem);
                self.new_chan(*dir, elem)
            }
            _ => {
                self.error(e0.start(), format!("{} is not a type", self.es(e0)));
                self.use_(&[e0]);
                INVALID
            }
        }
    }

    fn instantiated_type(&mut self, x: E, xlist: &[E]) -> Ty {
        let mut cause = String::new();
        let gtyp = self.generic_type(x, &mut cause);
        if !cause.is_empty() {
            let list = xlist.iter().map(|e| self.es(e)).collect::<Vec<_>>().join(", ");
            self.error(x.start(), format!("invalid operation: {}[{list}] ({cause})", self.es(x)));
        }
        if !self.is_valid(gtyp) {
            return gtyp; // reported before
        }
        let Some(targs) = self.type_list(xlist) else { return INVALID };

        let inst = self.instance(x.pos, gtyp, &targs, Ty::NIL);
        if !matches!(self.ty(inst), Type::Named(_) | Type::Alias(_)) {
            return INVALID;
        }

        // The type parameters of the generic type may not be set up yet. They
        // are looked at later, when all errors can be reported.
        let xlist = xlist.to_vec();
        self.later(move |c| {
            c.record_instance(x, &targs, inst);
            let (obj, tparams) = match c.ty(inst) {
                Type::Alias(a) => (a.obj, c.alias_type_params(inst)),
                _ => (c.named_obj(inst), c.named_type_params(inst)),
            };
            let name = c.name(obj);
            if !c.validate_t_arg_len(x.pos, &name, tparams.len() as isize, targs.len() as isize) {
                return;
            }
            match c.verify(x.pos, &tparams, &targs) {
                (i, Err(err)) => {
                    let pos = xlist.get(i as usize).map_or(x.pos, |e| e.start());
                    c.soft_error(pos, err);
                }
                _ => c.mono_record_instance(x.pos, &tparams, &targs, &xlist),
            }
        });
        inst
    }

    /// The constant length >= 0 of an array, or a negative value after an error.
    fn array_length(&mut self, e: E) -> i64 {
        // `type T[P any] ...` without the constraint looks like an array, so
        // mention that possibility.
        if let Some(name) = expr_name(e) {
            let obj = self.lookup(name);
            if obj.is_nil() {
                self.error(e.pos, format!("undefined array length {name} or missing type constraint"));
                return -1;
            }
            if !matches!(self.obj(obj).kind, ObjKind::Const { .. }) {
                self.error(e.pos, format!("invalid array length {name}"));
                return -1;
            }
        }

        let mut x = Operand::default();
        self.expr(None, &mut x, e);
        if x.mode != Mode::Constant {
            if x.is_valid() {
                self.error(x.pos(), format!("array length {} must be constant", self.os(&x)));
            }
            return -1;
        }
        let is_integer = self.is_integer(x.typ);
        if is_integer || self.is_untyped(x.typ) {
            // Also converts values such as 2.0 to integers.
            let val = x.val.as_ref().and_then(|v| self.representable_const(v, BasicKind::Int));
            if let Some(Const::Int(n)) = val {
                if let Some(n) = i64::try_from(&n).ok().filter(|n| *n >= 0) {
                    return n;
                }
            }
        }
        let msg = if is_integer {
            format!("invalid array length {}", self.os(&x))
        } else {
            format!("array length {} must be integer", self.os(&x))
        };
        self.error(x.pos(), msg);
        -1
    }

    /// The types denoted by `list`, or `None` if one is invalid. All elements are checked.
    pub fn type_list(&mut self, list: &[E]) -> Option<Vec<Ty>> {
        let types: Vec<Ty> = list.iter().map(|x| self.var_type(x)).collect();
        types.iter().all(|&t| self.is_valid(t)).then_some(types)
    }
}
