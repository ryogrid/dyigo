//! Port of types2/decl.go.

use crate::check::{refs, synthetic_expr, ObjSet};
use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use crate::typestring::Qualifier;
use crate::version::{GO1_18, GO1_23, GO1_9};
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::cell::Cell;
use std::rc::Rc;

/// Where the scope of the names declared by `s` begins.
fn spec_end(s: &ValueSpec) -> Pos {
    let last = s.values.last().or(s.ty.as_ref()).map_or(0, |e| e.end);
    // Inherited expressions precede the declaration.
    last.max(s.names.last().map_or(s.pos, |n| n.pos + n.name.len() as Pos))
}

impl Checker {
    /// Declares `obj` in `scope`, visible from `pos`, and records it as the
    /// definition of `id`, if any.
    pub fn declare(&mut self, scope: ScopeId, id: Option<&'static Ident>, obj: ObjId, pos: Pos) {
        // The blank identifier does not introduce a binding.
        if *self.obj(obj).name != *"_" {
            let alt = self.scope_insert(scope, obj);
            if alt.is_some() {
                let mut err = ErrorDesc::new();
                err.addf(self.obj(obj).pos, format!("{} redeclared in this block", self.obj(obj).name));
                self.add_alt_decl(&mut err, alt);
                self.report(err);
                return;
            }
            self.obj_mut(obj).scope_pos = pos;
        }
        if let Some(id) = id {
            self.record_def(id, obj);
        }
    }

    /// Checks the declaration of `obj` in its own environment, which determines
    /// its type, and its value if it is a constant.
    ///
    /// An object is white (no type), grey (on the object path: type pending) or
    /// black (has a type). Reaching a grey object means there is a cycle, which
    /// may be valid.
    pub fn obj_decl(&mut self, obj: ObjId) {
        if self.obj_path_idx.contains_key(&obj) {
            let valid = self.valid_cycle(obj);
            match self.obj(obj).kind {
                // The type may be unknown if it depends on the initialization
                // value. The cycle is then reported by `init_order`.
                ObjKind::Const { .. } | ObjKind::Var { .. } if !valid || self.obj_type(obj).is_nil() => {
                    self.obj_mut(obj).typ = INVALID;
                }
                ObjKind::TypeName if !valid => self.obj_mut(obj).typ = INVALID,
                // Functions always have a signature, here still an empty one.
                _ => {}
            }
            assert!(self.obj_type(obj).is_some());
            return;
        }
        if self.obj_type(obj).is_some() {
            return;
        }

        self.push(obj);
        let d = self.obj_map.get(&obj).expect("object without declaration").clone();
        let env = Env { scope: d.file, version: d.version, ..Env::default() };
        let saved = std::mem::replace(&mut self.env, env);
        // Dependencies of consts, vars and functions are collected in `env.decl`
        // to find initialization cycles.
        match self.obj(obj).kind {
            ObjKind::Const { .. } => {
                self.env.decl = obj;
                self.const_decl(obj, d.vtyp, d.init, d.inherited);
            }
            ObjKind::Var { .. } => {
                self.env.decl = obj;
                self.var_decl(obj, &d.lhs, d.vtyp, d.init);
            }
            ObjKind::TypeName => {
                self.type_decl(obj, d.tdecl.expect("type without declaration"));
                self.collect_methods(obj); // only top-level types have methods
            }
            ObjKind::Func { .. } => self.func_decl(obj, d.fdecl.expect("function without declaration")),
            _ => unreachable!(),
        }
        self.env = saved;
        self.pop();
    }

    /// Is the cycle starting with `obj` valid? Reports an error if not.
    fn valid_cycle(&mut self, obj: ObjId) -> bool {
        let cycle = self.obj_path[self.obj_path_idx[&obj]..].to_vec();
        let mut nval = 0; // constants and variables
        let mut ndef = 0; // type definitions
        for &o in &cycle {
            match self.obj(o).kind {
                ObjKind::Const { .. } | ObjKind::Var { .. } => nval += 1,
                ObjKind::TypeName => {
                    // Cycles through type parameter lists are fine (go.dev/issue/68162).
                    if self.env.in_tparam_list && self.is_generic(self.obj_type(o)) {
                        return true;
                    }
                    if !self.is_alias(o) {
                        ndef += 1;
                    }
                }
                _ => {}
            }
        }
        // Cycles of only constants and variables are reported by `init_order`.
        // Cycles of only types and functions need a type definition; aliases
        // alone would expand forever.
        if nval == cycle.len() || nval == 0 && ndef > 0 {
            return true;
        }
        let start = self.first_in_src(&cycle);
        self.cycle_error(&cycle, start);
        false
    }

    /// The index of the object that comes first in the source.
    pub fn first_in_src(&self, path: &[ObjId]) -> usize {
        (0..path.len()).min_by_key(|&i| self.obj(path[i]).pos).unwrap_or(0)
    }

    /// Reports a declaration cycle starting with `cycle[start]`.
    pub fn cycle_error(&mut self, cycle: &[ObjId], start: usize) {
        let obj = cycle[start];
        let is_type = self.is_type_name(obj);
        if is_type {
            // Give an alias a type, to avoid follow-on errors.
            let t = self.obj_type(obj);
            if let Type::Alias(a) = self.ty_mut(t) {
                a.from_rhs = INVALID;
            }
        }
        let names: Vec<String> = cycle.iter().map(|&o| self.cycle_name(o)).collect();
        let (pos, name) = (self.obj(obj).pos, &names[start]);
        if cycle.len() == 1 {
            let what = if is_type { "invalid recursive type" } else { "invalid cycle in declaration" };
            self.error(pos, format!("{what}: {name} refers to itself"));
            return;
        }
        let mut err = ErrorDesc::new();
        let what = if is_type { "invalid recursive type" } else { "invalid cycle in declaration of" };
        err.addf(pos, format!("{what} {name}"));
        let mut i = start;
        for k in 0..cycle.len() {
            let next = (start + k + 1) % cycle.len();
            err.addf(self.obj(cycle[i]).pos, format!("{} refers to {}", names[i], names[next]));
            i = next;
        }
        self.report(err);
    }

    /// The possibly qualified name, with type arguments for instances.
    fn cycle_name(&mut self, o: ObjId) -> String {
        let t = self.obj_type(o);
        if t.is_some() {
            let n = self.as_named(t);
            if n.is_some() && self.named(n).inst.is_some() {
                return self.ts(n);
            }
        }
        format!("{}{}", self.package_prefix(self.obj(o).pkg, Qualifier::Check), self.obj(o).name)
    }

    fn const_decl(&mut self, obj: ObjId, typ: Option<E>, init: Option<E>, inherited: bool) {
        // Until here, the value of the constant is that of iota.
        let ObjKind::Const { val } = &mut self.obj_mut(obj).kind else { unreachable!() };
        let iota = val.replace(Const::Unknown);
        let saved = (std::mem::replace(&mut self.env.iota, iota), self.env.errpos.take());
        self.const_decl1(obj, typ, init, inherited);
        (self.env.iota, self.env.errpos) = saved;
    }

    fn const_decl1(&mut self, obj: ObjId, typ: Option<E>, init: Option<E>, inherited: bool) {
        if let Some(typ) = typ {
            let t = self.typ(typ);
            if !self.is_const_type(t) {
                let u = self.underlying(t);
                if self.is_valid(u) {
                    self.error(typ.start(), format!("invalid constant type {}", self.ts(t)));
                }
                self.obj_mut(obj).typ = INVALID;
                return;
            }
            self.obj_mut(obj).typ = t;
        }
        let mut x = Operand::default();
        if let Some(init) = init {
            if inherited {
                // Errors are about the constant, not the expression it repeats.
                self.env.errpos = Some(self.obj(obj).pos);
            }
            self.expr(None, &mut x, init);
        }
        self.init_const(obj, &mut x);
    }

    fn var_decl(&mut self, obj: ObjId, lhs: &[ObjId], typ: Option<E>, init: Option<E>) {
        if let Some(typ) = typ {
            // With several variables on the left, the others stay without type,
            // since otherwise they would count as checked.
            let t = self.var_type(typ);
            self.obj_mut(obj).typ = t;
        }
        let Some(init) = init else {
            if typ.is_none() {
                self.obj_mut(obj).typ = INVALID; // reported by arity
            }
            return;
        };
        if lhs.len() <= 1 {
            let target = self.new_target(self.obj_type(obj), &self.name(obj));
            let mut x = Operand::default();
            self.expr(target.as_ref(), &mut x, init);
            self.init_var(obj, &mut x, "variable declaration");
            return;
        }
        // Several variables and one expression: all have the given type, or
        // else the types of the expression's values.
        if typ.is_some() {
            let t = self.obj_type(obj);
            for &v in lhs {
                self.obj_mut(v).typ = t;
            }
        }
        self.init_vars(lhs, &[init], None);
    }

    /// Is `typ` a type constraint of another package?
    pub fn is_imported_constraint(&mut self, typ: Ty) -> bool {
        let named = self.as_named(typ);
        if named.is_nil() {
            return false;
        }
        let pkg = self.obj(self.named(named).obj).pkg;
        if pkg == self.pkg || pkg.is_nil() {
            return false;
        }
        let u = self.underlying(named);
        matches!(self.ty(u), Type::Interface(_)) && !self.iface_is_method_set(u)
    }

    fn type_decl(&mut self, obj: ObjId, tdecl: &'static TypeSpec) {
        // The right side, and whether a version error was reported, for later.
        let state = Rc::new(Cell::new((Ty::NIL, false)));
        let st = state.clone();
        self.later(move |c| {
            let t = c.as_named(c.obj_type(obj));
            if t.is_some() {
                c.valid_type(t);
            }
            let (rhs, version_err) = st.get();
            if !version_err && c.is_imported_constraint(rhs) {
                let what = format!("using type constraint {}", c.ts(rhs));
                c.verify_version(tdecl.ty.start(), GO1_18, &what);
            }
        });

        let tparam0 = tdecl.tparams.first().map(|p| p.name.pos);
        let scope = self.env.scope;
        let mut version_err = false;
        if tdecl.alias {
            // The highest requirement first avoids two rounds of version changes.
            if let Some(pos) = tparam0 {
                version_err = !self.verify_version(pos, GO1_23, "generic type alias");
            }
            if !version_err {
                version_err = !self.verify_version(tdecl.name.pos, GO1_9, "type alias");
            }
            state.set((Ty::NIL, version_err));

            let alias = self.new_alias(obj, Ty::NIL);
            if tparam0.is_some() {
                self.open_scope(tdecl.name.pos);
                self.collect_type_params(&tdecl.tparams, |c, l| c.alias_mut(alias).tparams = l);
            }
            let rhs = self.declared_type(&tdecl.ty, obj);
            state.set((rhs, version_err));
            self.alias_mut(alias).from_rhs = rhs;
            // See go.dev/issue/75884.
            if self.alias(alias).tparams.contains(&rhs) {
                self.error(tdecl.ty.start(), "cannot use type parameter declared in alias declaration as RHS");
                self.alias_mut(alias).from_rhs = INVALID;
            }
            self.env.scope = scope;
            return;
        }

        if let Some(pos) = tparam0 {
            version_err = !self.verify_version(pos, GO1_18, "type parameter");
            state.set((Ty::NIL, version_err));
        }
        let named = self.new_named(obj, Ty::NIL, &[]);
        if tparam0.is_some() {
            self.open_scope(tdecl.name.pos);
            self.collect_type_params(&tdecl.tparams, |c, l| c.named_mut(named).tparams = l);
        }
        let rhs = self.declared_type(&tdecl.ty, obj);
        state.set((rhs, version_err));
        self.named_mut(named).from_rhs = rhs;
        if self.is_type_param(rhs) {
            self.error(tdecl.ty.start(), "cannot use a type parameter as RHS in type declaration");
            self.named_mut(named).from_rhs = INVALID;
        }
        self.env.scope = scope;
    }

    /// Declares type parameters and checks their constraints. `set` stores the
    /// list in the generic type or signature.
    pub fn collect_type_params(
        &mut self, list: &'static [dyigo_syntax::ast::TypeParam], set: impl FnOnce(&mut Checker, TyList),
    ) {
        // Their scope starts at the beginning of the list, so they may refer to each other.
        let scope_pos = list.first().map_or(0, |p| p.name.pos);
        let tparams: Vec<Ty> = list.iter().map(|p| self.declare_type_param(&p.name, scope_pos)).collect();
        // The constraints may use the parameterized type, as in T[P T[P]] (go.dev/issue/47887).
        let bound_list = self.bind_tparams(&tparams);
        set(self, bound_list);

        // Type parameter lists do not nest: each declaration has its own
        // environment, and function literals are checked later.
        assert!(!self.env.in_tparam_list);
        self.env.in_tparam_list = true;
        let mut bound = Ty::NIL;
        for (i, p) in list.iter().enumerate() {
            // Grouped parameters share a bound, which also keeps them grouped when printed.
            if i == 0 || p.constraint.id != list[i - 1].constraint.id {
                bound = self.bound(&p.constraint);
                if self.is_type_param(bound) {
                    self.error(p.constraint.start(), "cannot use a type parameter as constraint");
                    bound = INVALID;
                }
            }
            self.tparam_mut(tparams[i]).bound = bound;
        }
        self.env.in_tparam_list = false;
    }

    fn bound(&mut self, x: E) -> Ty {
        // Constraint literals ~T and A|B are wrapped in an implicit interface.
        if matches!(x.kind, ExprKind::Unary(UnOp::Tilde, _) | ExprKind::Binary(BinOp::Or, ..)) {
            let e = synthetic_expr(x.pos, ExprKind::InterfaceType(vec![InterfaceElem::Embedded(x.clone())]));
            let t = self.typ(e);
            if let Type::Interface(i) = self.ty_mut(t) {
                i.implicit = true;
            }
            return t;
        }
        self.typ(x)
    }

    pub fn declare_type_param(&mut self, name: &'static Ident, scope_pos: Pos) -> Ty {
        // The invalid bound is a placeholder until the constraint is known.
        let tname = self.new_type_name(name.pos, self.pkg, &name.name, Ty::NIL);
        let tpar = self.new_type_param(tname, INVALID); // sets the type of tname
        self.declare(self.env.scope, Some(name), tname, scope_pos);
        tpar
    }

    /// Adds the methods found by `collect_objects` to the type declared by `obj`.
    fn collect_methods(&mut self, obj: ObjId) {
        let Some(methods) = self.methods.remove(&obj) else { return };
        let base = self.as_named(self.obj_type(obj));
        if base.is_some() {
            // The underlying type may not be set up yet (go.dev/issue/52529).
            self.later(move |c| c.check_field_uniqueness(base));
        }
        let mut mset = ObjSet::default();
        for m in methods {
            let alt = mset.insert(self, m);
            if alt.is_some() {
                let at = self.pos_string(self.obj(alt).pos);
                let msg = format!("method {}.{} already declared at {at}", self.obj(obj).name, self.obj(m).name);
                self.error(self.obj(m).pos, msg);
            } else if base.is_some() {
                self.named_add_method(base, m);
            }
        }
    }

    /// Fields and methods of a type must have distinct names.
    fn check_field_uniqueness(&mut self, base: Ty) {
        let u = self.underlying(base);
        let Type::Struct { fields, .. } = self.ty(u) else { return };
        let fields = fields.clone();
        let mut mset = ObjSet::default();
        for i in 0..self.named_num_methods(base) {
            let m = self.named_method(base, i);
            mset.insert(self, m);
        }
        for &fld in fields.iter().filter(|f| *self.obj(**f).name != *"_").collect::<Vec<_>>() {
            let alt = mset.insert(self, fld);
            if alt.is_some() {
                // Fields are unique among themselves, so this is a method.
                let mut err = ErrorDesc::new();
                err.addf(self.obj(alt).pos, format!("field and method with the same name {}", self.obj(fld).name));
                self.add_alt_decl(&mut err, fld);
                self.report(err);
            }
        }
    }

    fn func_decl(&mut self, obj: ObjId, fdecl: &'static FuncDecl) {
        let sig = self.new_signature(Signature::default());
        self.obj_mut(obj).typ = sig; // guard against cycles
        self.func_type(sig, fdecl.recv.as_ref(), &fdecl.tparams, &fdecl.sig);

        let scope = self.sig(sig).scope;
        let s = self.scope_mut(scope);
        s.pos = fdecl.pos;
        s.end = fdecl.body.as_ref().map_or(fdecl.sig.pos, |b| b.end);

        let Some(body) = &fdecl.body else {
            if !fdecl.tparams.is_empty() {
                self.soft_error(fdecl.pos, "generic function is missing function body");
            }
            return; // implemented elsewhere
        };
        if !self.conf.ignore_func_bodies {
            // Bodies are checked after all package-level declarations.
            self.later(move |c| c.func_body(obj, sig, body, None));
        }
    }

    pub fn decl_stmt(&mut self, list: &'static [Decl]) {
        let pkg = self.pkg;
        for decl in list {
            let top = self.delayed.len();
            match decl {
                Decl::Const(s) => {
                    let values = refs(&s.values);
                    let mut lhs = vec![];
                    for (i, name) in s.names.iter().enumerate() {
                        let kind = ObjKind::Const { val: Some(Const::int(s.iota.into())) };
                        let obj = self.new_obj(kind, name.pos, pkg, &name.name, Ty::NIL);
                        lhs.push(obj);
                        self.const_decl(obj, s.ty.as_ref(), values.get(i).copied(), s.inherited);
                    }
                    self.arity(s.pos, &s.names, &values, true, s.inherited);
                    self.declare_local(&s.names, &lhs, spec_end(s), top);
                }
                Decl::Var(s) => {
                    let values = refs(&s.values);
                    let lhs: Vec<ObjId> =
                        s.names.iter().map(|n| self.new_var(VarKind::LocalVar, n.pos, pkg, &n.name, Ty::NIL)).collect();
                    for (i, &obj) in lhs.iter().enumerate() {
                        let typ = s.ty.as_ref();
                        if values.len() == 1 && lhs.len() > 1 {
                            // One multi-valued expression gives all variables their types.
                            self.var_decl(obj, &lhs, typ, Some(values[0]));
                            break;
                        }
                        self.var_decl(obj, &[], typ, values.get(i).copied());
                    }
                    if s.ty.is_none() || !values.is_empty() {
                        self.arity(s.pos, &s.names, &values, false, false);
                    }
                    self.declare_local(&s.names, &lhs, spec_end(s), top);
                }
                Decl::Type(s) => {
                    let obj = self.new_type_name(s.name.pos, pkg, &s.name.name, Ty::NIL);
                    // The scope of a type begins at its name.
                    self.declare(self.env.scope, Some(&s.name), obj, s.name.pos);
                    self.push(obj); // mark as grey
                    self.type_decl(obj, s);
                    self.pop();
                }
                Decl::Func(_) => unreachable!("function declaration in a statement"),
            }
        }
    }

    /// Declares local constants or variables. Their scope starts after the
    /// declaration, so function literals in it are processed before.
    fn declare_local(&mut self, names: &'static [Ident], objs: &[ObjId], scope_pos: Pos, top: usize) {
        self.process_delayed(top);
        for (name, &obj) in names.iter().zip(objs) {
            self.declare(self.env.scope, Some(name), obj, scope_pos);
        }
    }
}
