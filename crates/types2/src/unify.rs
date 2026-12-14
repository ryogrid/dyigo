//! Port of types2/unify.go.
//!
//! Unification makes two types structurally equivalent by determining types for
//! the given (bound) type parameters that occur in them. Differences between a
//! defined type and its underlying type are ignored if the other type is a
//! literal, as are those between an unbound type parameter and its core type.
//! Whether the types are then identical or assignable is checked later.

use crate::predicates::{tag, IfacePair};
use crate::types::*;
use dyigo_syntax::ast::ChanDir;
use dyigo_syntax::hash::HashMap;

/// Catches infinite recursion, see go.dev/issue/48619.
const DEPTH_LIMIT: usize = 50;

/// How types are compared: a set of flags.
pub type UnifyMode = u8;
/// Otherwise defined types unify with literals, channel directions are ignored,
/// and types unify with interfaces they implement.
pub const INEXACT: UnifyMode = 0;
/// The types may match inexactly at the top, but element types must match exactly.
pub const ASSIGN: UnifyMode = 1;
/// The types must be identical for suitable type arguments.
pub const EXACT: UnifyMode = 2;

pub struct Unifier {
    /// Each type parameter refers to a slot with its inferred type, or NIL.
    /// Joined type parameters share a slot.
    handles: HashMap<Ty, usize>,
    slots: Vec<Ty>,
    depth: usize,
    /// Use shared methods for better inference (since Go 1.21).
    interface_inference: bool,
}

impl Unifier {
    /// `targs` may be shorter than `tparams` and may contain NIL.
    pub fn new(tparams: &[Ty], targs: &[Ty], interface_inference: bool) -> Unifier {
        assert!(tparams.len() >= targs.len());
        let mut slots = targs.to_vec();
        slots.resize(tparams.len(), Ty::NIL);
        Unifier { handles: tparams.iter().enumerate().map(|(i, t)| (*t, i)).collect(), slots, depth: 0, interface_inference }
    }
    /// Reports whether `x` and `y` unify. May infer types as a side effect.
    pub fn unify(&mut self, c: &mut Checker, x: Ty, y: Ty, mode: UnifyMode) -> bool {
        self.nify(c, x, y, mode, None)
    }

    /// Unifies two type parameters. Fails if both have a type already.
    fn join(&mut self, x: Ty, y: Ty) -> bool {
        let (hx, hy) = (self.handles[&x], self.handles[&y]);
        if hx == hy {
            return true;
        }
        let (from, to) = match (self.slots[hx].is_some(), self.slots[hy].is_some()) {
            (true, true) => return false,
            (true, false) => (hy, hx),
            _ => (hx, hy),
        };
        for h in self.handles.values_mut().filter(|h| **h == from) {
            *h = to;
        }
        true
    }
    /// `x` if it is a type parameter to be inferred, otherwise NIL.
    fn as_bound_tparam(&self, c: &mut Checker, x: Ty) -> Ty {
        let x = c.unalias(x);
        if self.handles.contains_key(&x) { x } else { Ty::NIL }
    }
    /// The type inferred for `x`, or NIL.
    pub fn at(&self, x: Ty) -> Ty {
        self.slots[self.handles[&x]]
    }
    pub fn set(&mut self, x: Ty, t: Ty) {
        assert!(t.is_some());
        self.slots[self.handles[&x]] = t;
    }
    /// The number of type parameters without a type.
    pub fn unknowns(&self) -> usize {
        self.handles.values().filter(|h| self.slots[**h].is_nil()).count()
    }
    /// The types of `tparams`, NIL where unknown.
    pub fn inferred(&self, tparams: &[Ty]) -> Vec<Ty> {
        tparams.iter().map(|x| self.at(*x)).collect()
    }

    /// Corresponding changes belong into `Checker::identical`.
    fn nify(&mut self, c: &mut Checker, x: Ty, y: Ty, mode: UnifyMode, p: Option<&IfacePair>) -> bool {
        self.depth += 1;
        let r = self.nify1(c, x, y, mode, p);
        self.depth -= 1;
        r
    }
    fn nify1(&mut self, c: &mut Checker, mut x: Ty, mut y: Ty, mode: UnifyMode, p: Option<&IfacePair>) -> bool {
        if x == y || c.unalias(x) == c.unalias(y) {
            return true;
        }
        // The oracle panics here.
        if self.depth > DEPTH_LIMIT {
            return false;
        }

        // Unification is symmetric. If there is a defined type, have one in y;
        // if there is a bound type parameter, have one in x.
        if c.as_named(x).is_some() || self.as_bound_tparam(c, y).is_some() {
            (x, y) = (y, x);
        }

        // Unless exact, a defined type matches a type literal if its underlying
        // type does. Basic types count as literals here since they may be core
        // types of constraints. Wrong results are found at instantiation.
        if mode & EXACT == 0 {
            let ny = c.as_named(y);
            if ny.is_some() && c.is_type_lit(x) && !(self.interface_inference && c.is_interface(x)) {
                y = c.underlying(ny);
                if x == y || c.unalias(x) == c.unalias(y) {
                    return true;
                }
            }
        }

        // Cases with a bound type parameter. If there is just one, it is in x,
        // and y was not changed above.
        let (px, py) = (self.as_bound_tparam(c, x), self.as_bound_tparam(c, y));
        if px.is_some() && py.is_some() {
            if self.join(px, py) {
                return true;
            }
            // Both have an inferred type; they must match.
            return self.nify(c, self.at(px), self.at(py), mode, p);
        }
        if px.is_some() {
            let x = self.at(px);
            if x.is_nil() {
                self.set(px, y);
                return true;
            }
            return self.nify(c, x, y, mode, p) && self.update_inferred(c, px, x, y, mode);
        }

        // Unless exact, the methods of one of two interfaces must be a subset of
        // those of the other, and a type must have all methods of an interface.
        if self.interface_inference && mode & EXACT == 0 {
            // Look under names, but not under type parameters (go.dev/issue/60564).
            let (xi, yi) = (c.as_interface(x), c.as_interface(y));
            if xi.is_some() && yi.is_some() {
                let (xset, yset) = (c.iface_type_set(xi), c.iface_type_set(yi));
                if xset.comparable != yset.comparable || !c.terms_equal(&xset.terms, &yset.terms) {
                    return false;
                }
                if (IfacePair { x: xi, y: yi, prev: p }).seen() {
                    return true;
                }
                let (mut xm, mut ym) = (&xset.methods, &yset.methods);
                if xm.len() > ym.len() {
                    (xm, ym) = (ym, xm);
                }
                let ymap: HashMap<String, ObjId> = ym.iter().map(|m| (c.obj_id(*m), *m)).collect();
                // As in the oracle, the stack of pairs starts anew.
                return xm.iter().all(|m| {
                    ymap.get(&c.obj_id(*m)).is_some_and(|n| {
                        let (s, t) = (c.obj_type(*m), c.obj_type(*n));
                        self.nify(c, s, t, EXACT, None)
                    })
                });
            }
            if xi.is_some() || yi.is_some() {
                let (xi, y) = if yi.is_some() { (yi, x) } else { (xi, y) };
                let xset = c.iface_type_set(xi);
                return xset.methods.iter().all(|m| {
                    let (pkg, name) = (c.obj(*m).pkg, c.name(*m));
                    let (f, ..) = c.lookup_field_or_method(y, false, pkg, &name, false);
                    if f.is_nil() || !c.is_func_obj(f) {
                        return false;
                    }
                    c.complete_method(f);
                    // Generic methods never satisfy interface methods.
                    let (s, t) = (c.obj_type(*m), c.obj_type(f));
                    c.sig(t).tparams.is_empty() && self.nify(c, s, t, EXACT, p)
                });
            }
        }

        // Any type parameter left is unbound. Have one in x.
        if c.is_type_param(y) {
            (x, y) = (y, x);
        }

        // Element types must match exactly in assignments.
        let emode = if mode & ASSIGN != 0 { mode | EXACT } else { mode };

        // Keep the alias names for inferred types (go.dev/issue/67628).
        let yorig = y;
        let (x, y) = (c.unalias(x), c.unalias(y));

        match (c.ty(x), c.ty(y)) {
            // A type argument's underlying type must match the core type.
            (Type::TypeParam(_), _) => {
                let cx = c.core_type(x);
                // y may be a defined type, so use a mode that looks under it.
                cx.is_some() && self.nify(c, cx, yorig, ASSIGN, p)
            }
            (Type::Basic(a, _), Type::Basic(b, _)) => a == b,
            (Type::Array { len: m, elem: a }, Type::Array { len: n, elem: b }) => {
                let (m, n, a, b) = (*m, *n, *a, *b);
                (m < 0 || n < 0 || m == n) && self.nify(c, a, b, emode, p)
            }
            (Type::Slice(a), Type::Slice(b)) | (Type::Pointer(a), Type::Pointer(b)) => {
                let (a, b) = (*a, *b);
                self.nify(c, a, b, emode, p)
            }
            (Type::Struct { fields: a, tags: s }, Type::Struct { fields: b, tags: t }) => {
                if a.len() != b.len() {
                    return false;
                }
                let (a, b, s, t) = (a.clone(), b.clone(), s.clone(), t.clone());
                a.iter().zip(b.iter()).enumerate().all(|(i, (f, g))| {
                    let (ft, gt) = (c.obj_type(*f), c.obj_type(*g));
                    tag(&s, i) == tag(&t, i) && c.same_field(*f, *g) && self.nify(c, ft, gt, emode, p)
                })
            }
            (Type::Tuple(a), Type::Tuple(b)) => {
                let (a, b) = (a.clone(), b.clone());
                self.nify_vars(c, &a, &b, mode, p)
            }
            (Type::Signature(a), Type::Signature(b)) => {
                let (a, b) = (a.clone(), b.clone());
                if a.variadic != b.variadic {
                    return false;
                }
                // The tuples count as a level of their own.
                self.depth += 1;
                let r = self.nify_vars(c, &a.params, &b.params, emode, p) && self.nify_vars(c, &a.results, &b.results, emode, p);
                self.depth -= 1;
                r
            }
            (Type::Interface(_), Type::Interface(_)) => {
                let (a, b) = (c.iface_type_set(x), c.iface_type_set(y));
                if a.comparable != b.comparable || !c.terms_equal(&a.terms, &b.terms) || a.methods.len() != b.methods.len() {
                    return false;
                }
                // See Checker::identical about cycles.
                let q = IfacePair { x, y, prev: p };
                q.seen()
                    || a.methods.iter().zip(&b.methods).all(|(f, g)| {
                        let (ft, gt) = (c.obj_type(*f), c.obj_type(*g));
                        c.obj_id(*f) == c.obj_id(*g) && self.nify(c, ft, gt, EXACT, Some(&q))
                    })
            }
            (Type::Map { key: j, elem: a }, Type::Map { key: k, elem: b }) => {
                let (j, k, a, b) = (*j, *k, *a, *b);
                self.nify(c, j, k, emode, p) && self.nify(c, a, b, emode, p)
            }
            (Type::Chan { dir: d, elem: a }, Type::Chan { dir: e, elem: b }) => {
                let (same, a, b) = (d == e, *a, *b);
                (mode & EXACT == 0 || same) && self.nify(c, a, b, emode, p)
            }
            (Type::Named(_), Type::Named(_)) => {
                // Unify the type arguments even if the origins differ, for
                // better error messages (go.dev/issue/53692).
                let (a, b) = (c.named_type_args(x), c.named_type_args(y));
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(s, t)| self.nify(c, *s, *t, mode, p)) && c.identical_origin(x, y)
            }
            _ => false,
        }
    }
    fn nify_vars(&mut self, c: &mut Checker, x: &[ObjId], y: &[ObjId], mode: UnifyMode, p: Option<&IfacePair>) -> bool {
        x.len() == y.len()
            && x.iter().zip(y).all(|(v, w)| {
                let (v, w) = (c.obj_type(*v), c.obj_type(*w));
                self.nify(c, v, w, mode, p)
            })
    }
    /// The type `x` inferred for `px` unified with `y`. Decides which of them to
    /// keep, independent of their order, or fails if that is impossible.
    fn update_inferred(&mut self, c: &mut Checker, px: Ty, x: Ty, y: Ty, mode: UnifyMode) -> bool {
        let (xi, yi) = (c.as_interface(x), c.as_interface(y));
        let (xn, yn) = (c.as_named(x).is_some(), c.as_named(y).is_some());
        if xi.is_some() && yi.is_some() {
            // It is unknown which of two defined types has the right name.
            if xn && yn {
                return c.identical(x, y);
            }
            // Otherwise the method sets must match. The common methods do.
            if c.iface_type_set(xi).methods.len() != c.iface_type_set(yi).methods.len() {
                return false;
            }
        } else if xi.is_some() || yi.is_some() {
            // Either could be a match (go.dev/issue/60933).
            return false;
        }
        // Prefer a defined type, then a directed channel: values of the other
        // type remain assignable (go.dev/issue/43056, go.dev/issue/62157).
        if mode & EXACT == 0 && !xn {
            let u = c.underlying(y);
            if yn || matches!(c.ty(u), Type::Chan { dir, .. } if *dir != ChanDir::Both) {
                self.set(px, y);
            }
        }
        true
    }
}

impl Checker {
    /// The underlying interface of `x`, or NIL if it is a type parameter or not
    /// an interface.
    pub fn as_interface(&mut self, x: Ty) -> Ty {
        if self.is_type_param(x) {
            return Ty::NIL;
        }
        let u = self.underlying(x);
        if matches!(self.ty(u), Type::Interface(_)) { u } else { Ty::NIL }
    }
}
