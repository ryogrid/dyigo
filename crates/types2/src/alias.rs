//! Port of types2/alias.go.

use crate::subst::make_subst_map;
use crate::types::*;
use dyigo_syntax::Pos;

impl Checker {
    pub fn alias_origin(&self, a: Ty) -> Ty {
        self.alias(a).orig
    }
    pub fn alias_type_params(&self, a: Ty) -> TyList {
        self.alias(a).tparams.clone()
    }
    pub fn alias_type_args(&self, a: Ty) -> TyList {
        self.alias(a).targs.clone()
    }
    pub fn alias_rhs(&self, a: Ty) -> Ty {
        self.alias(a).from_rhs
    }
    /// Looks through aliases (`Unalias`); other types are returned unchanged.
    /// NIL if the alias is not set up yet.
    pub fn unalias(&mut self, a0: Ty) -> Ty {
        let Type::Alias(a) = self.ty(a0) else { return a0 };
        if a.actual.is_some() {
            return a.actual;
        }
        let mut t = a.from_rhs;
        while let Type::Alias(a) = self.ty(t) {
            t = a.from_rhs;
        }
        self.alias_mut(a0).actual = t;
        t
    }
    /// The Named type `t` denotes, or NIL.
    pub fn as_named(&mut self, t: Ty) -> Ty {
        let t = self.unalias(t);
        if matches!(self.ty(t), Type::Named(_)) { t } else { Ty::NIL }
    }
    pub fn new_alias(&mut self, obj: ObjId, rhs: Ty) -> Ty {
        let a = self.new_type(Type::Alias(Alias {
            obj, orig: Ty::NIL, tparams: no_types(), targs: no_types(), from_rhs: rhs, actual: Ty::NIL,
        }));
        self.alias_mut(a).orig = a;
        if self.obj_type(obj).is_nil() {
            self.obj_mut(obj).typ = a;
        }
        // Ensures that `actual` is set at the end of type checking.
        self.needs_cleanup(a);
        a
    }
    pub fn new_alias_instance(&mut self, pos: Pos, orig: Ty, targs: &[Ty], expanding: Ty) -> Ty {
        assert!(!targs.is_empty());
        let Alias { obj, tparams, from_rhs, .. } = self.alias(orig).clone();
        let (pkg, name) = (self.obj(obj).pkg, self.name(obj));
        let obj = self.new_type_name(pos, pkg, &name, Ty::NIL);
        let rhs = self.subst(pos, from_rhs, &make_subst_map(&tparams, targs), expanding);
        let res = self.new_alias(obj, rhs);
        let a = self.alias_mut(res);
        a.orig = orig;
        a.tparams = tparams;
        a.targs = targs.into();
        res
    }
    pub fn alias_cleanup(&mut self, a: Ty) {
        self.unalias(a);
    }
}
