//! Port of types2/instantiate.go.

use crate::subst::make_subst_map;
use crate::types::*;
use crate::typestring::{Qualifier, TypeWriter};
use crate::version::GO1_20;
use dyigo_syntax::Pos;

impl Checker {
    /// Instantiates a generic Named, Alias or Signature without verifying constraints.
    /// `expanding` is the instance being expanded, or NIL. An identical instance
    /// is reused. INVALID if there is an error, such as a wrong number of type
    /// arguments. A Named instance may be unexpanded.
    pub fn instance(&mut self, pos: Pos, orig: Ty, targs: &[Ty], expanding: Ty) -> Ty {
        let h = self.instance_hash(orig, targs);
        let inst = self.ctxt_lookup(&h, orig, targs);
        if inst.is_some() {
            return inst;
        }
        let res = match self.ty(orig) {
            Type::Named(_) => self.new_named_instance(pos, orig, targs),
            Type::Alias(a) => {
                let (obj, n) = (a.obj, a.tparams.len());
                if !self.validate_t_arg_len(pos, &self.name(obj), n as isize, targs.len() as isize) {
                    return INVALID;
                }
                if n == 0 {
                    return orig;
                }
                self.new_alias_instance(pos, orig, targs, expanding)
            }
            Type::Signature(s) => {
                // Possibly a generic method of an instantiated type.
                assert!(s.rparams.is_empty());
                let tparams = s.tparams.clone();
                if tparams.len() != targs.len() {
                    let mut w = TypeWriter::new(self, Qualifier::Full);
                    w.typ(orig);
                    let name = w.buf;
                    self.validate_t_arg_len(pos, &name, tparams.len() as isize, targs.len() as isize);
                    return INVALID;
                }
                if tparams.is_empty() {
                    return orig;
                }
                let mut sig = self.subst(pos, orig, &make_subst_map(&tparams, targs), Ty::NIL);
                // Copy the signature if nothing was substituted.
                if sig == orig {
                    sig = self.new_signature(self.sig(orig).clone());
                }
                self.sig_mut(sig).tparams = no_types();
                sig
            }
            x => panic!("cannot instantiate {x:?}"),
        };
        self.ctxt_update(h, orig, targs, res)
    }
    /// Reports an error if the number of type arguments is wrong.
    pub fn validate_t_arg_len(&mut self, pos: Pos, name: &str, want: isize, got: isize) -> bool {
        if got == want {
            return true;
        }
        let qual = if got < want { "not enough" } else { "too many" };
        self.error(pos, format!("{qual} type arguments for type {name}: have {got}, want {want}"));
        false
    }
    /// Checks that the type arguments satisfy their constraints. Returns the
    /// index of the first that does not, with the reason.
    pub fn verify(&mut self, pos: Pos, tparams: &[Ty], targs: &[Ty]) -> (isize, Result<(), String>) {
        let smap = make_subst_map(tparams, targs);
        for (i, tpar) in tparams.iter().enumerate() {
            // Ensure that the bound is a (possibly implicit) interface.
            self.tparam_iface(*tpar);
            // The bound may depend on the same type parameters.
            let bound = self.subst(pos, self.tparam(*tpar).bound, &smap, Ty::NIL);
            let mut cause = String::new();
            if !self.implements(targs[i], bound, true, &mut cause) {
                return (i as isize, Err(cause));
            }
        }
        (-1, Ok(()))
    }

    /// Does `v` implement `t` (or satisfy it, if `t` is used as a constraint)?
    pub fn implements(&mut self, v: Ty, t: Ty, constraint: bool, cause: &mut String) -> bool {
        let (vu, tu) = (self.underlying(v), self.underlying(t));
        if vu == INVALID || tu == INVALID {
            return true; // avoid follow-on errors
        }
        if let Type::Pointer(base) = *self.ty(vu) {
            if self.underlying(base) == INVALID {
                return true;
            }
        }
        let verb = if constraint { "satisfy" } else { "implement" };

        if !matches!(self.ty(tu), Type::Interface(_)) {
            let detail =
                if self.is_interface_ptr(tu) { self.interface_ptr_error(t) } else { format!("{} is not an interface", self.ts(t)) };
            *cause = format!("{} does not {verb} {} ({detail})", self.ts(v), self.ts(t));
            return false;
        }
        let tset = self.iface_type_set(tu);
        if self.tset_is_all(&tset) {
            return true;
        }
        // The empty set is a subset of any set.
        let vset = matches!(self.ty(vu), Type::Interface(_)).then(|| self.iface_type_set(vu));
        if vset.as_ref().is_some_and(|s| s.terms.is_empty()) {
            return true;
        }
        if tset.terms.is_empty() {
            *cause = format!("cannot {verb} {} (empty type set)", self.ts(t));
            return false;
        }
        if !self.has_all_methods(v, t, true, &mut |c, x, y| c.identical(x, y), cause) {
            *cause = format!("{} does not {verb} {} {cause}", self.ts(v), self.ts(t));
            return false;
        }
        if !tset.has_terms() {
            return self.check_comparability(v, &tset, constraint, verb, cause);
        }
        // All types of an interface V must be in the type set of T.
        if let Some(vset) = vset {
            if !self.tset_subset_of(&vset, &tset) {
                *cause = format!("{} does not {verb} {}", self.ts(v), self.ts(t));
                return false;
            }
            return self.check_comparability(v, &tset, constraint, verb, cause);
        }
        // Otherwise V itself must be.
        if !self.terms_include(&tset.terms, v) {
            // Suggest ~T if that would include V.
            let mut alt = Ty::NIL;
            for x in &tset.terms {
                let u = self.underlying(x.typ);
                if !x.tilde && self.identical(x.typ, u) && self.term_includes(Term { tilde: true, ..*x }, v) {
                    alt = x.typ;
                    break;
                }
            }
            let detail = if alt.is_some() {
                format!("possibly missing ~ for {} in {}", self.ts(alt), self.ts(t))
            } else if self.mentions(tu, v) {
                format!("{} mentions {}, but {} is not in the type set of {}", self.ts(t), self.ts(v), self.ts(v), self.ts(t))
            } else {
                format!("{} missing in {}", self.ts(v), self.terms_string(&tset.terms))
            };
            *cause = format!("{} does not {verb} {} ({detail})", self.ts(v), self.ts(t));
            return false;
        }
        self.check_comparability(v, &tset, constraint, verb, cause)
    }
    /// If all types of `tset` are comparable, `v` must be comparable.
    fn check_comparability(&mut self, v: Ty, tset: &TypeSet, constraint: bool, verb: &str, cause: &mut String) -> bool {
        if !self.tset_is_comparable(tset, None) || self.comparable_type(v, false).is_none() {
            return true;
        }
        // Since Go 1.20 ordinary interfaces satisfy comparable, although
        // comparing them may panic.
        if constraint && self.comparable_type(v, true).is_none() {
            if self.allow_version(GO1_20) {
                return true;
            }
            *cause = format!("{} to {verb} comparable requires go1.20 or later", self.ts(v));
            return false;
        }
        *cause = format!("{} does not {verb} comparable", self.ts(v));
        false
    }
    /// Does `t` mention `typ` in an embedded element or term, whether it is in
    /// the type set or not?
    pub fn mentions(&mut self, t: Ty, typ: Ty) -> bool {
        match self.ty(t) {
            Type::Interface(it) => it.embeddeds.clone().into_iter().any(|e| self.mentions(e, typ)),
            Type::Union(terms) => terms.clone().iter().any(|x| self.mentions(x.typ, typ)),
            _ => self.identical(t, typ),
        }
    }
}
