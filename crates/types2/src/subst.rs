//! Port of types2/subst.go: substitution of type parameters.

use crate::types::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

/// Type parameters to types. A NIL type leaves the parameter as it is.
pub type SubstMap = dyigo_syntax::hash::HashMap<Ty, Ty>;

pub fn make_subst_map(tpars: &[Ty], targs: &[Ty]) -> SubstMap {
    assert_eq!(tpars.len(), targs.len());
    tpars.iter().copied().zip(targs.iter().copied()).collect()
}

struct Subster<'a> {
    pos: Pos,
    smap: &'a SubstMap,
    /// The instance being expanded, or NIL.
    expanding: Ty,
}

/// Applies `f` to each element. `None` if nothing changes.
fn subst_list<T: Copy + PartialEq>(list: &[T], mut f: impl FnMut(T) -> T) -> Option<Vec<T>> {
    let mut out: Option<Vec<T>> = None;
    for (i, t) in list.iter().enumerate() {
        let u = f(*t);
        if u != *t {
            out.get_or_insert_with(|| list.to_vec())[i] = u;
        }
    }
    out
}

impl Checker {
    /// Replaces type parameters in `typ`. The type itself is not modified; the
    /// same handle is returned if nothing was substituted.
    pub fn subst(&mut self, pos: Pos, typ: Ty, smap: &SubstMap, expanding: Ty) -> Ty {
        if smap.is_empty() || typ.is_nil() {
            return typ;
        }
        self.subst_typ(&Subster { pos, smap, expanding }, typ)
    }
    /// `subst` for a parameter or result list.
    pub fn subst_vars(&mut self, pos: Pos, vars: &ObjList, smap: &SubstMap) -> ObjList {
        self.subst_var_list(&Subster { pos, smap, expanding: Ty::NIL }, vars).unwrap_or_else(|| vars.clone())
    }

    fn subst_typ(&mut self, s: &Subster, typ: Ty) -> Ty {
        match self.ty(typ) {
            Type::Nil | Type::Basic(..) => typ,
            Type::TypeParam(_) => match s.smap.get(&typ) {
                Some(t) if t.is_some() => *t,
                _ => typ,
            },
            Type::Alias(a) => {
                let (orig, targs) = (a.orig, a.targs.clone());
                let n = self.alias(orig).tparams.len();
                if n == 0 {
                    return typ; // not parameterized
                }
                if targs.len() != n {
                    return INVALID; // error reported elsewhere
                }
                match subst_list(&targs, |t| self.subst_typ(s, t)) {
                    Some(targs) => self.new_alias_instance(s.pos, orig, &targs, s.expanding),
                    None => typ,
                }
            }
            Type::Named(_) => {
                // Don't do anything here that expands typ.
                let orig = self.named_origin(typ);
                let n = self.named_type_params(orig).len();
                if n == 0 {
                    return typ;
                }
                let targs = self.named_type_args(typ);
                if targs.len() != n {
                    return INVALID;
                }
                match subst_list(&targs, |t| self.subst_typ(s, t)) {
                    Some(targs) => self.instance(s.pos, orig, &targs, s.expanding),
                    None => typ,
                }
            }
            Type::Array { len, elem } => {
                let (len, elem) = (*len, *elem);
                let e = self.subst_or_invalid(s, elem);
                if e == elem { typ } else { self.new_array(e, len) }
            }
            Type::Slice(elem) => {
                let elem = *elem;
                let e = self.subst_or_invalid(s, elem);
                if e == elem { typ } else { self.new_slice(e) }
            }
            Type::Pointer(elem) => {
                let elem = *elem;
                let e = self.subst_typ(s, elem);
                if e == elem { typ } else { self.new_pointer(e) }
            }
            Type::Map { key, elem } => {
                let (key, elem) = (*key, *elem);
                let (k, e) = (self.subst_typ(s, key), self.subst_typ(s, elem));
                if k == key && e == elem { typ } else { self.new_map(k, e) }
            }
            Type::Chan { dir, elem } => {
                let (dir, elem) = (*dir, *elem);
                let e = self.subst_typ(s, elem);
                if e == elem { typ } else { self.new_chan(dir, e) }
            }
            Type::Struct { fields, tags } => {
                let (fields, tags) = (fields.clone(), tags.clone());
                match self.subst_var_list(s, &fields) {
                    Some(fields) => self.new_type(Type::Struct { fields, tags }),
                    None => typ,
                }
            }
            Type::Tuple(vars) => {
                let vars = vars.clone();
                match self.subst_var_list(s, &vars) {
                    Some(vars) => self.new_type(Type::Tuple(vars)),
                    None => typ,
                }
            }
            Type::Union(terms) => {
                // Duplicate terms are fine: the type set normalizes them.
                let terms = terms.clone();
                match subst_list(&terms, |t| Term { typ: self.subst_typ(s, t.typ), ..t }) {
                    Some(terms) => self.new_union(terms),
                    None => typ,
                }
            }
            Type::Signature(sig) => {
                let sig = sig.clone();
                self.subst_signature(s, typ, sig)
            }
            Type::Interface(it) => {
                let (methods, embeddeds) = (it.methods.clone(), it.embeddeds.clone());
                let new_methods = subst_list(&methods, |m| self.subst_func(s, m));
                let new_embeddeds = subst_list(&embeddeds, |t| self.subst_typ(s, t));
                if new_methods.is_none() && new_embeddeds.is_none() {
                    // The receiver may still depend on type parameters; that is
                    // handled by named_expand_rhs.
                    return typ;
                }
                let methods = new_methods.unwrap_or(methods);
                let iface = self.new_interface();
                // Methods whose receiver is the original interface get the new one.
                let methods = self.replace_recv_type(&methods, typ, iface).unwrap_or(methods);
                let Interface { embed_pos, implicit, complete, .. } = self.iface(typ).clone();
                *self.iface_mut(iface) =
                    Interface { methods, embeddeds: new_embeddeds.unwrap_or(embeddeds), embed_pos, implicit, complete, tset: None };
                iface
            }
        }
    }
    fn subst_signature(&mut self, s: &Subster, typ: Ty, mut sig: Signature) -> Ty {
        // The receiver is left alone: it is handled with interfaces and named
        // types. Substituting it here could recurse without end.
        //
        // If the type parameters of the signature are being substituted, it is
        // being instantiated, and the caller removes them. Otherwise this is a
        // generic method of a generic type. It gets type parameters of its own,
        // since their constraints may refer to receiver type parameters, and
        // since they must differ between instances of the receiver type.
        let mut smap;
        let mut s = Subster { ..*s };
        let generic = sig.tparams.first().is_some_and(|t| !s.smap.contains_key(t));
        if generic {
            smap = s.smap.clone();
            let mut fresh = vec![];
            for tp in sig.tparams.iter() {
                let ftp = self.clone_type_param(*tp, true);
                smap.insert(*tp, ftp);
                // Instantiations of all these are tracked at the same vertex.
                self.mono.record_canon(ftp, *tp);
                fresh.push(ftp);
            }
            for (tp, ftp) in sig.tparams.iter().zip(&fresh) {
                let bound = self.subst(s.pos, self.tparam(*tp).bound, &smap, s.expanding);
                self.tparam_mut(*ftp).bound = bound;
            }
            sig.tparams = fresh.into();
            s.smap = &smap;
        }
        let params = self.subst_var_list(&s, &sig.params);
        let results = self.subst_var_list(&s, &sig.results);
        if params.is_none() && results.is_none() && !generic {
            return typ;
        }
        sig.params = params.unwrap_or(sig.params);
        sig.results = results.unwrap_or(sig.results);
        sig.scope = ScopeId::NIL;
        self.new_signature(sig)
    }
    /// An element type may be missing if it is used before it is set up, as in
    /// `type T[P any] []func(_ T([]_))`.
    fn subst_or_invalid(&mut self, s: &Subster, typ: Ty) -> Ty {
        if typ.is_nil() { INVALID } else { self.subst_typ(s, typ) }
    }
    fn subst_var_list(&mut self, s: &Subster, vars: &ObjList) -> Option<ObjList> {
        subst_list(vars, |v| {
            let typ = self.obj_type(v);
            let t = self.subst_typ(s, typ);
            if t == typ { v } else { self.clone_var(v, t) }
        })
        .map(Rc::from)
    }
    fn subst_func(&mut self, s: &Subster, f: ObjId) -> ObjId {
        let typ = self.obj_type(f);
        let t = self.subst_typ(s, typ);
        if t == typ { f } else { self.clone_func(f, t) }
    }

    /// A copy of variable `v` with another type, which remembers its origin.
    pub fn clone_var(&mut self, v: ObjId, typ: Ty) -> ObjId {
        let mut o = self.obj(v).clone();
        let ObjKind::Var { origin, .. } = &mut o.kind else { panic!("not a variable") };
        *origin = self.origin(v);
        o.typ = typ;
        self.objs.push(o);
        ObjId(self.objs.len() as u32 - 1)
    }
    pub fn clone_func(&mut self, f: ObjId, typ: Ty) -> ObjId {
        let mut o = self.obj(f).clone();
        let ObjKind::Func { origin, .. } = &mut o.kind else { panic!("not a function") };
        *origin = self.origin(f);
        o.typ = typ;
        self.objs.push(o);
        ObjId(self.objs.len() as u32 - 1)
    }
    /// Copies the methods with receiver type `old`, giving them receiver type
    /// `new`. `None` if there are none.
    pub fn replace_recv_type(&mut self, list: &[ObjId], old: Ty, new: Ty) -> Option<Vec<ObjId>> {
        subst_list(list, |m| {
            let mut sig = self.sig(self.obj_type(m)).clone();
            if sig.recv.is_nil() || self.obj_type(sig.recv) != old {
                return m;
            }
            sig.recv = self.clone_var(sig.recv, new);
            let sig = self.new_signature(sig);
            self.clone_func(m, sig)
        })
    }
}
