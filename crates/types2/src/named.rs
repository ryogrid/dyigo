//! Port of types2/named.go, without lazy loading from export data.
//!
//! Type parameters, right-hand side and methods of an instance are derived from
//! its origin when first needed ("unpacked"), because instances are created
//! while their origin is still being checked. Methods are expanded one by one.
//! An instance is recorded in the context before it is expanded, which ends
//! cycles.

use crate::subst::make_subst_map;
use crate::types::*;
use dyigo_syntax::Pos;

impl Checker {
    /// Finishes an entry of `cleaners`.
    pub fn cleanup_type(&mut self, t: Ty) {
        match self.ty(t) {
            Type::Named(_) => self.named_cleanup(t),
            Type::TypeParam(_) => self.tparam_cleanup(t),
            Type::Interface(_) => self.iface_cleanup(t),
            Type::Alias(_) => self.alias_cleanup(t),
            x => panic!("no cleanup for {x:?}"),
        }
    }
    /// Makes type parameters and right-hand side of `n` available. Returns `n`.
    pub fn named_unpack(&mut self, n: Ty) -> Ty {
        let x = self.named(n);
        if x.unpacked {
            return n;
        }
        if let Some(inst) = &x.inst {
            let orig = inst.orig;
            self.named_unpack(orig);
            let rhs = self.named_expand_rhs(n);
            let o = self.named(orig);
            let (tparams, no_methods) = (o.tparams.clone(), o.methods.is_empty());
            let x = self.named_mut(n);
            x.from_rhs = rhs;
            x.tparams = tparams;
            x.has_methods = no_methods;
        } else {
            self.named_mut(n).has_methods = true;
        }
        self.named_mut(n).unpacked = true;
        n
    }
    fn alloc_named(&mut self, obj: ObjId, inst: Option<Instance>, from_rhs: Ty, methods: Vec<ObjId>) -> Ty {
        let t = self.new_type(Type::Named(Named {
            obj, inst, unpacked: false, has_methods: false, has_under: false, has_var_size: false, var_size: false,
            allow_nil_rhs: false, from_rhs, tparams: no_types(), underlying: Ty::NIL, methods,
        }));
        if self.obj_type(obj).is_nil() {
            self.obj_mut(obj).typ = t;
        }
        self.needs_cleanup(t);
        t
    }
    /// `from_rhs` may be NIL and set later.
    pub fn new_named(&mut self, obj: ObjId, from_rhs: Ty, methods: &[ObjId]) -> Ty {
        self.alloc_named(obj, None, from_rhs, methods.to_vec())
    }
    /// The object of an instance is synthetic and records the position of the
    /// instantiation. Call `instance` instead, which avoids duplicates.
    pub fn new_named_instance(&mut self, pos: Pos, orig: Ty, targs: &[Ty]) -> Ty {
        assert!(!targs.is_empty());
        let o = self.named(orig).obj;
        let (pkg, name) = (self.obj(o).pkg, self.name(o));
        let obj = self.new_type_name(pos, pkg, &name, Ty::NIL);
        self.alloc_named(obj, Some(Instance { orig, targs: targs.into(), expanded_methods: 0 }), Ty::NIL, vec![])
    }
    pub fn named_cleanup(&mut self, n: Ty) {
        // Instances are expanded when needed.
        if self.named(n).inst.is_none() {
            self.named_underlying(n);
        }
    }
    /// The declared object, for an instance that of the origin.
    pub fn named_obj(&self, t: Ty) -> ObjId {
        self.named(self.named_origin(t)).obj
    }
    /// The generic type of an instance, otherwise `t`.
    pub fn named_origin(&self, t: Ty) -> Ty {
        self.named(t).inst.as_ref().map_or(t, |i| i.orig)
    }
    /// Non-empty for generic types and their instances.
    pub fn named_type_params(&mut self, t: Ty) -> TyList {
        self.named_unpack(t);
        self.named(t).tparams.clone()
    }
    pub fn named_set_type_params(&mut self, t: Ty, tparams: &[Ty]) {
        assert!(self.named(t).inst.is_none());
        self.named_unpack(t);
        self.named_mut(t).tparams = self.bind_tparams(tparams);
    }
    /// Empty unless `t` is an instance.
    pub fn named_type_args(&self, t: Ty) -> TyList {
        self.named(t).inst.as_ref().map_or_else(no_types, |i| i.targs.clone())
    }
    pub fn named_num_methods(&mut self, t: Ty) -> isize {
        let orig = self.named_origin(t);
        self.named_unpack(orig);
        self.named(orig).methods.len() as isize
    }
    /// The i'th declared method. The receiver base type of the result is `t`.
    /// For an instance the signature has no receiver type parameters.
    pub fn named_method(&mut self, t: Ty, i: isize) -> ObjId {
        self.named_unpack(t);
        let Some(inst) = &self.named(t).inst else { return self.named(t).methods[i as usize] };
        let n = self.named(inst.orig).methods.len();
        let x = self.named_mut(t);
        if x.methods.len() != n {
            x.methods.resize(n, ObjId::NIL);
        }
        if x.methods[i as usize].is_nil() {
            let m = self.named_expand_method(t, i);
            let x = self.named_mut(t);
            x.methods[i as usize] = m;
            let inst = x.inst.as_mut().unwrap();
            inst.expanded_methods += 1;
            x.has_methods = inst.expanded_methods == n;
        }
        self.named(t).methods[i as usize]
    }
    /// Substitutes the type arguments in the i'th method of the origin.
    pub fn named_expand_method(&mut self, t: Ty, i: isize) -> ObjId {
        let inst = self.named(t).inst.clone().expect("not an instance");
        let orig = self.named_method(inst.orig, i);
        self.complete_method(orig);
        let old_sig = self.obj_type(orig);
        let Signature { rparams, recv, .. } = self.sig(old_sig).clone();

        // The result must differ from the declared method even if nothing is
        // substituted: it is not generic anymore. The numbers of parameters and
        // arguments may differ in invalid code.
        let mut new_sig = old_sig;
        if rparams.len() == inst.targs.len() {
            new_sig = self.subst(self.obj(orig).pos, old_sig, &make_subst_map(&rparams, &inst.targs), t);
        }
        if new_sig == old_sig {
            new_sig = self.new_signature(self.sig(old_sig).clone());
        }
        let rtyp = if self.has_ptr_recv(orig) { self.new_pointer(t) } else { t };
        let recv = self.clone_var(recv, rtyp);
        let s = self.sig_mut(new_sig);
        s.recv = recv;
        s.rparams = no_types();
        self.clone_func(orig, new_sig)
    }
    /// Ensures that the signature of a declared method is set up. Interface
    /// methods and methods of checked packages are complete.
    pub fn complete_method(&mut self, m: ObjId) {
        if self.obj_map.contains_key(&m) {
            self.obj_decl(m);
        }
    }
    pub fn named_set_underlying(&mut self, t: Ty, u: Ty) {
        assert!(u.is_some() && self.as_named(u).is_nil(), "invalid underlying type");
        let n = self.named_mut(t);
        assert!(n.inst.is_none());
        n.from_rhs = u;
        n.allow_nil_rhs = false;
        n.unpacked = true;
        n.has_methods = true;
        n.underlying = u;
        n.has_under = true;
    }
    /// Adds `m` unless there is a method of that name.
    pub fn named_add_method(&mut self, t: Ty, m: ObjId) {
        assert!(self.named(t).inst.is_none());
        self.named_unpack(t);
        if self.named_method_index(t, &self.name(m), false) < 0 {
            self.named_mut(t).methods.push(m);
        }
    }
    /// Negative if there is no such method.
    pub fn named_method_index(&self, t: Ty, name: &str, fold_case: bool) -> isize {
        if name == "_" {
            return -1;
        }
        let same = |m: &ObjId| {
            let n = &self.obj(*m).name;
            **n == *name || fold_case && n.to_lowercase() == name.to_lowercase()
        };
        self.named(t).methods.iter().position(same).map_or(-1, |i| i as isize)
    }
    /// The right-hand side of the declaration; `n` must be unpacked.
    pub fn named_rhs(&self, n: Ty) -> Ty {
        self.named(n).from_rhs
    }
    /// `Named.Underlying`. NIL if the right-hand side is not known yet.
    pub fn named_underlying(&mut self, n: Ty) -> Ty {
        self.named_unpack(n);
        if self.named(n).from_rhs.is_nil() {
            return Ty::NIL;
        }
        if !self.named(n).has_under {
            self.named_resolve_underlying(n);
        }
        self.named(n).underlying
    }
    /// Follows the chain of aliases and named types to a type literal or
    /// predeclared type, which becomes the underlying type of all named types on
    /// the way. Direct cycles were broken by `direct_cycles`.
    pub fn named_resolve_underlying(&mut self, n: Ty) {
        let mut path = vec![];
        let mut rhs = n;
        let u = loop {
            match self.ty(rhs) {
                Type::Nil => return, // incomplete, don't memoize
                Type::Alias(_) => rhs = self.unalias(rhs),
                Type::Named(t) => {
                    if t.has_under {
                        break t.underlying;
                    }
                    if path.contains(&rhs) {
                        break INVALID;
                    }
                    path.push(rhs);
                    self.named_unpack(rhs);
                    rhs = self.named(rhs).from_rhs;
                }
                _ => break rhs,
            }
        };
        for t in path {
            let t = self.named_mut(t);
            if !t.has_under {
                t.underlying = u;
                t.has_under = true;
            }
        }
    }
    /// Index and method of that name, or (-1, NIL). Expands only that method.
    pub fn named_lookup_method(&mut self, n: Ty, pkg: PkgId, name: &str, fold_case: bool) -> (isize, ObjId) {
        self.named_unpack(n);
        if self.same_pkg(self.obj(self.named(n).obj).pkg, pkg) || crate::store::is_exported(name) || fold_case {
            let i = self.named_method_index(self.named_origin(n), name, fold_case);
            if i >= 0 {
                return (i, self.named_method(n, i));
            }
        }
        (-1, ObjId::NIL)
    }
    /// The right-hand side of an instance as if it were declared: that of the
    /// origin with the type arguments substituted.
    pub fn named_expand_rhs(&mut self, n: Ty) -> Ty {
        let Named { obj, inst, .. } = self.named(n).clone();
        let Instance { orig, targs, .. } = inst.expect("not an instance");
        let Named { tparams, from_rhs: orig_rhs, .. } = self.named(orig).clone();
        if targs.len() != tparams.len() || orig_rhs.is_nil() {
            return INVALID;
        }
        // Blocks infinite instantiation.
        let h = self.instance_hash(orig, &targs);
        self.ctxt_update(h, orig, &targs, n);

        let rhs = self.subst(self.obj(obj).pos, orig_rhs, &make_subst_map(&tparams, &targs), n);

        // The receiver of interface methods must be the named type.
        if let Type::Interface(it) = self.ty(rhs) {
            let (methods, embeddeds) = (it.methods.clone(), it.embeddeds.clone());
            if let Some(methods) = self.replace_recv_type(&methods, orig, n) {
                // Nothing may have been substituted; then we need a new interface.
                let mut iface = rhs;
                if rhs == orig_rhs {
                    iface = self.new_interface();
                    let it = self.iface_mut(iface);
                    it.complete = true;
                    it.embeddeds = embeddeds;
                }
                let it = self.iface_mut(iface);
                it.methods = methods;
                it.tset = None;
                return iface;
            }
        }
        rhs
    }
    /// The underlying type without expanding instances; may be NIL.
    pub fn safe_underlying(&mut self, typ: Ty) -> Ty {
        let t = self.as_named(typ);
        if t.is_some() { self.named(t).underlying } else { self.underlying(typ) }
    }
}
