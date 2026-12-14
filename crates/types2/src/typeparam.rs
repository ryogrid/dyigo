//! Port of types2/typeparam.go.

use crate::types::*;

impl Checker {
    /// `constraint` may be NIL and set later.
    pub fn new_type_param(&mut self, obj: ObjId, constraint: Ty) -> Ty {
        let t = self.new_type_param_internal(obj, constraint);
        // tparam_iface may change the bound, so it must be called at least once.
        self.needs_cleanup(t);
        t
    }
    /// For type parameters that are only used during inference.
    pub fn new_type_param_internal(&mut self, obj: ObjId, constraint: Ty) -> Ty {
        let id = self.next_id;
        self.next_id += 1;
        let t = self.new_type(Type::TypeParam(TypeParam { id, obj, index: -1, bound: constraint }));
        if self.obj_type(obj).is_nil() {
            self.obj_mut(obj).typ = t;
        }
        t
    }
    /// Makes a type parameter list, setting the indices.
    pub fn bind_tparams(&mut self, list: &[Ty]) -> TyList {
        for (i, t) in list.iter().enumerate() {
            let p = self.tparam_mut(*t);
            assert!(p.index < 0, "type parameter bound more than once");
            p.index = i as i32;
        }
        list.into()
    }
    /// A copy of `t` with its own identity and without constraint.
    pub fn clone_type_param(&mut self, t: Ty, cleanup: bool) -> Ty {
        let TypeParam { obj, index, .. } = *self.tparam(t);
        let (pos, pkg, name) = (self.obj(obj).pos, self.obj(obj).pkg, self.name(obj));
        let obj = self.new_type_name(pos, pkg, &name, Ty::NIL);
        let t = if cleanup { self.new_type_param(obj, Ty::NIL) } else { self.new_type_param_internal(obj, Ty::NIL) };
        self.tparam_mut(t).index = index;
        t
    }
    pub fn tparam_obj(&self, t: Ty) -> ObjId {
        self.tparam(t).obj
    }
    pub fn tparam_index(&self, t: Ty) -> isize {
        self.tparam(t).index as isize
    }
    pub fn tparam_constraint(&self, t: Ty) -> Ty {
        self.tparam(t).bound
    }
    pub fn tparam_cleanup(&mut self, t: Ty) {
        self.tparam_iface(t);
    }
    /// The constraint interface of `t`. Other constraints are wrapped into an
    /// implicit interface.
    pub fn tparam_iface(&mut self, t: Ty) -> Ty {
        let bound = self.tparam(t).bound;
        if bound.is_nil() {
            return self.empty_interface; // not set up due to an error
        }
        // Avoid the recursion through a type parameter used as constraint. Both
        // errors are reported elsewhere.
        if self.is_type_param(bound) {
            return self.empty_interface;
        }
        let u = self.underlying(bound);
        if u == INVALID {
            return self.empty_interface;
        }
        let mut ityp = u;
        if !matches!(self.ty(u), Type::Interface(_)) {
            ityp = self.new_interface_type(&[], &[bound]);
            self.iface_mut(ityp).implicit = true;
            self.tparam_mut(t).bound = ityp;
        }
        if self.iface(ityp).tset.is_none() {
            // The position of the bound, if there is one.
            let n = self.as_named(bound);
            let obj = if n.is_some() { self.named(n).obj } else { self.tparam(t).obj };
            self.compute_interface_type_set(self.obj(obj).pos, ityp);
        }
        ityp
    }
    /// The specific terms of the constraint of type parameter `t` (or an alias
    /// of one); empty if there are none (`is`).
    pub fn tparam_terms(&mut self, t: Ty) -> Vec<Term> {
        let t = self.unalias(t);
        let iface = self.tparam_iface(t);
        let s = self.iface_type_set(iface);
        if s.has_terms() { s.terms.clone() } else { vec![] }
    }
}
