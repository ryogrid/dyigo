//! Port of types2/under.go.

use crate::types::*;
use dyigo_syntax::ast::ChanDir;

impl Checker {
    /// `t.Underlying()`: never Named, Alias or TypeParam. The underlying type of
    /// a type parameter is its constraint interface. NIL for NIL and for types
    /// that are not set up yet.
    pub fn underlying(&mut self, t: Ty) -> Ty {
        let t = self.unalias(t);
        match self.ty(t) {
            Type::Named(_) => self.named_underlying(t),
            Type::TypeParam(_) => self.tparam_iface(t),
            _ => t,
        }
    }
    /// All (type, underlying type) pairs of the type set of `t`; just `t` itself if it is
    /// not a type parameter. (NIL, NIL) stands for "no specific types" (`typeset`, `all`).
    pub fn typeset(&mut self, t: Ty) -> Vec<(Ty, Ty)> {
        let p = self.unalias(t);
        if matches!(self.ty(p), Type::TypeParam(_)) {
            let iface = self.tparam_iface(p);
            let s = self.iface_type_set(iface);
            return self.tset_pairs(&s);
        }
        vec![(t, self.underlying(t))]
    }
    /// `underIs`: does `f` hold for all underlying types of the type set?
    pub fn under_is(&mut self, t: Ty, f: &mut dyn FnMut(&mut Checker, Ty) -> bool) -> bool {
        self.typeset(t).into_iter().all(|(_, u)| f(self, u))
    }
    /// `commonUnder`: the single underlying type of all types in the type set of
    /// `t`; channels may differ in direction. `cond` returns an error message to stop.
    pub fn common_under(&mut self, t: Ty, cond: &mut dyn FnMut(&mut Checker, Ty, Ty) -> Option<String>) -> Result<Ty, String> {
        let (mut ct, mut cu) = (Ty::NIL, Ty::NIL);
        for (t, u) in self.typeset(t) {
            if let Some(err) = cond(self, t, u) {
                return Err(err);
            }
            if u.is_nil() {
                return Err("no specific type".into());
            }
            if cu.is_nil() {
                (ct, cu) = (t, u);
                continue;
            }
            if let (Type::Chan { dir: cdir, elem: celem }, Type::Chan { dir, elem }) = (self.ty(cu), self.ty(u)) {
                let (cdir, celem, dir, elem) = (*cdir, *celem, *dir, *elem);
                if !self.identical(celem, elem) {
                    return Err(format!("channels {} and {} have different element types", self.ts(ct), self.ts(t)));
                }
                // Keep the restricted direction.
                if cdir == dir {
                } else if cdir == ChanDir::Both {
                    (ct, cu) = (t, u);
                } else if dir != ChanDir::Both {
                    return Err(format!("channels {} and {} have conflicting directions", self.ts(ct), self.ts(t)));
                }
                continue;
            }
            if !self.identical(cu, u) {
                return Err(format!("{} and {} have different underlying types", self.ts(ct), self.ts(t)));
            }
        }
        Ok(cu)
    }
    /// `common_under` without a condition, NIL if there is none.
    pub fn core_type(&mut self, t: Ty) -> Ty {
        self.common_under(t, &mut |_, _, _| None).unwrap_or_default()
    }
}
