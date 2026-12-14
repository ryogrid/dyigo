//! Port of types2/signature.go.

use crate::assignments::measure;
use crate::subst::make_subst_map;
use crate::types::*;
use crate::version::GO1_18;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;

impl Checker {
    /// `NewSignatureType`. The caller guarantees that the last parameter of a
    /// variadic signature has a suitable type.
    pub fn new_signature_type(
        &mut self, recv: ObjId, recv_type_params: &[Ty], type_params: &[Ty], params: &[ObjId], results: &[ObjId], variadic: bool,
    ) -> Ty {
        assert!(!variadic || !params.is_empty(), "variadic function must have at least one parameter");
        assert!(recv.is_some() || recv_type_params.is_empty(), "function with receiver type parameters must have a receiver");
        let rparams = self.bind_tparams(recv_type_params);
        let tparams = self.bind_tparams(type_params);
        self.new_signature(Signature {
            rparams, tparams, recv, params: params.into(), results: results.into(), variadic, ..Signature::default()
        })
    }

    /// Checks a function or method type and completes `sig` with it.
    pub fn func_type(
        &mut self, sig: Ty, recv_par: Option<&'static Param>, tparams: &'static [dyigo_syntax::ast::TypeParam],
        ftyp: &'static FuncType,
    ) {
        self.open_scope(ftyp.pos);
        let scope = self.env.scope;
        self.scope_mut(scope).is_func = true;
        self.sig_mut(sig).scope = scope;

        // The scopes of all type parameters start after the method name.
        let (mut recv, mut rparams) = (ObjId::NIL, no_types());
        if let Some(par) = recv_par {
            (recv, rparams) = self.collect_recv(par, ftyp.pos);
        }
        if !tparams.is_empty() {
            self.collect_type_params(tparams, |c, l| c.sig_mut(sig).tparams = l);
        }
        let params = self.collect_params(VarKind::ParamVar, &ftyp.params, ftyp.variadic);
        let results = self.collect_params(VarKind::ResultVar, &ftyp.results, false);

        // Those of receiver, parameters and results start after the signature.
        let last = ftyp.results.last().or(ftyp.params.last());
        let scope_pos = last.map_or(ftyp.pos, |p| p.ty.end);
        if let Some(Param { name: Some(name), .. }) = recv_par {
            self.declare(scope, Some(name), recv, scope_pos);
        }
        self.declare_params(&ftyp.params, &params, scope_pos);
        self.declare_params(&ftyp.results, &results, scope_pos);

        let s = self.sig_mut(sig);
        s.recv = recv;
        s.rparams = rparams;
        s.params = params.into();
        s.results = results.into();
        s.variadic = ftyp.variadic;
        self.close_scope();
    }

    /// Returns the receiver variable and its type parameters. Only the latter
    /// are declared here: the receiver must not be shadowed by them.
    fn collect_recv(&mut self, rparam: &'static Param, scope_pos: Pos) -> (ObjId, TyList) {
        let (rptr, rbase, rtparams) = self.unpack_recv(&rparam.ty, true);
        let mut recv_type = INVALID;
        let mut recv_tparams = no_types();
        if rtparams.is_empty() {
            // Reports an uninstantiated generic type; `valid_recv` does the rest.
            recv_type = self.var_type(&rparam.ty);
            // Methods on instantiated types are not permitted, also if the
            // instance is hidden behind aliases and pointers.
            let mut t = self.unpointer(recv_type);
            while let Type::Alias(a) = self.ty(t) {
                let base = self.unpointer(a.from_rhs);
                let generic = match self.ty(base) {
                    Type::Named(_) => !self.named_type_params(base).is_empty(),
                    Type::Alias(_) => !self.alias_type_params(base).is_empty(),
                    _ => false,
                };
                if generic {
                    self.error(rbase.start(), format!("cannot define new methods on instantiated type {}", self.ts(base)));
                    recv_type = INVALID; // avoid follow-on errors
                    break;
                }
                t = base;
            }
        } else {
            // rbase must be resolved before the type parameters are declared,
            // which may have the same name (go.dev/issue/52038).
            let mut base_type = Ty::NIL;
            let mut cause = String::new();
            let t = self.generic_type(rbase, &mut cause);
            if self.is_valid(t) {
                match self.ty(t) {
                    Type::Named(_) => base_type = t,
                    // The receiver type remains invalid (go.dev/issue/70417).
                    _ => self.error(rbase.start(), format!("cannot define new methods on generic alias type {}", self.ts(t))),
                }
            } else if !cause.is_empty() {
                self.error(rbase.start(), cause);
            }

            let mut tpars = vec![];
            for &(e, ident) in &rtparams {
                let tpar = self.declare_type_param(ident, scope_pos);
                tpars.push(tpar);
                // They count as definitions and as uses (go.dev/issue/68670).
                let obj = self.tparam(tpar).obj;
                self.record_use(ident, obj);
                self.record_type(e, Mode::TypExpr, tpar);
            }
            recv_tparams = self.bind_tparams(&tpars);

            if base_type.is_some() {
                self.collect_recv_bounds(base_type, &tpars, rbase);
                // The type parameters are also the type arguments of the receiver.
                self.verify_version(rbase.start(), GO1_18, "type instantiation");
                recv_type = self.instance(rparam.ty.pos, base_type, &tpars, Ty::NIL);
                self.record_instance(rbase, &tpars, recv_type);
                if rptr && self.is_valid(recv_type) {
                    recv_type = self.new_pointer(recv_type);
                }
                self.record_parenthesized_recv_types(&rparam.ty, recv_type);
            }
        }

        let recv = match &rparam.name {
            Some(name) => self.new_var(VarKind::RecvVar, name.pos, self.pkg, &name.name, recv_type),
            None => {
                let pos = rparam.ty.start();
                let recv = self.new_var(VarKind::RecvVar, pos, self.pkg, "", recv_type);
                self.record_implicit(pos, recv);
                recv
            }
        };
        // Delayed because it may expand types prematurely (go.dev/issue/51232).
        self.later(move |c| c.valid_recv(rbase.start(), recv));
        (recv, recv_tparams)
    }

    /// Gives receiver type parameters the bounds of those of the base type.
    fn collect_recv_bounds(&mut self, base_type: Ty, tpars: &[Ty], rbase: E) {
        let base_tpars = self.named_type_params(base_type);
        if tpars.len() != base_tpars.len() {
            let got = measure(tpars.len(), "type parameter");
            let msg = format!("receiver declares {got}, but receiver base type declares {}", base_tpars.len());
            self.error(rbase.start(), msg);
            return;
        }
        // The bounds may refer to the type parameters of the base type.
        let smap = make_subst_map(&base_tpars, tpars);
        for (&tpar, &base) in tpars.iter().zip(base_tpars.iter()) {
            self.mono.record_canon(tpar, base);
            let pos = self.obj(self.tparam(tpar).obj).pos;
            let bound = self.subst(pos, self.tparam(base).bound, &smap, Ty::NIL);
            self.tparam_mut(tpar).bound = bound;
        }
    }

    fn unpointer(&self, mut t: Ty) -> Ty {
        while let Type::Pointer(base) = self.ty(t) {
            t = *base;
        }
        t
    }

    /// Records the types of all parts of a receiver type such as `(*(T[P]))`.
    fn record_parenthesized_recv_types(&mut self, mut expr: E, mut typ: Ty) {
        loop {
            self.record_type(expr, Mode::TypExpr, typ);
            match &expr.kind {
                ExprKind::Paren(x) => expr = x,
                ExprKind::Star(x) => {
                    let Type::Pointer(base) = *self.ty(typ) else { return };
                    expr = x;
                    typ = base;
                }
                _ => return,
            }
        }
    }

    /// The variables for a parameter or result list. They are not declared yet.
    fn collect_params(&mut self, kind: VarKind, list: &'static [Param], variadic: bool) -> Vec<ObjId> {
        let mut params = vec![];
        let mut typ = Ty::NIL;
        for (i, p) in list.iter().enumerate() {
            // Grouped parameters share a type expression.
            if i == 0 || p.ty.id != list[i - 1].ty.id {
                typ = self.var_type(&p.ty);
            }
            if let Some(name) = &p.name {
                params.push(self.new_var(kind, name.pos, self.pkg, &name.name, typ));
            } else {
                let pos = p.ty.start();
                let par = self.new_var(kind, pos, self.pkg, "", typ);
                self.record_implicit(pos, par);
                params.push(par);
            }
        }
        if let (true, Some(&last)) = (variadic, params.last()) {
            // The syntax has the element type.
            let t = self.new_slice(self.obj_type(last));
            self.obj_mut(last).typ = t;
        }
        params
    }

    fn declare_params(&mut self, list: &'static [Param], params: &[ObjId], scope_pos: Pos) {
        for (p, &par) in list.iter().zip(params) {
            if let Some(name) = &p.name {
                self.declare(self.env.scope, Some(name), par, scope_pos);
            }
        }
    }

    /// The receiver must be T or *T, where T is a type defined in this package
    /// that is not a pointer or interface.
    fn valid_recv(&mut self, pos: Pos, recv: ObjId) {
        let recv_type = self.obj_type(recv);
        let (rtyp, _) = self.deref(recv_type);
        let atyp = self.unalias(rtyp);
        if !self.is_valid(atyp) {
            return; // reported before
        }
        match self.ty(atyp) {
            Type::Named(_) => {
                let obj = self.named_obj(atyp);
                if self.obj(obj).pkg != self.pkg || self.obj(obj).name.starts_with("_Ctype_") {
                    self.error(pos, format!("cannot define new methods on non-local type {}", self.ts(rtyp)));
                    return;
                }
                let u = self.underlying(atyp);
                let cause = match self.ty(u) {
                    Type::Basic(BasicKind::UnsafePointer, _) => "unsafe.Pointer",
                    Type::Pointer(_) | Type::Interface(_) => "pointer or interface type",
                    _ => return,
                };
                self.error(pos, format!("invalid receiver type {} ({cause})", self.ts(rtyp)));
            }
            Type::Basic(..) => self.error(pos, format!("cannot define new methods on non-local type {}", self.ts(rtyp))),
            _ => self.error(pos, format!("invalid receiver type {}", self.ts(recv_type))),
        }
    }
}
