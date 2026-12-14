//! Port of types2/predicates.go.

use crate::subst::make_subst_map;
use crate::termlist::terms_is_all;
use crate::types::*;
use dyigo_syntax::hash::HashSet;

/// A stack of interface pairs being compared, to detect cycles.
pub struct IfacePair<'a> {
    pub x: Ty,
    pub y: Ty,
    pub prev: Option<&'a IfacePair<'a>>,
}

impl IfacePair<'_> {
    fn identical(&self, q: &IfacePair) -> bool {
        self.x == q.x && self.y == q.y || self.x == q.y && self.y == q.x
    }
    /// Is the pair already further down the stack?
    pub fn seen(&self) -> bool {
        let mut p = self.prev;
        while let Some(q) = p {
            if q.identical(self) {
                return true;
            }
            p = q.prev;
        }
        false
    }
}

// The is_x predicates are false for type parameters; the all_x predicates hold
// for a type parameter if is_x holds for all specific types of its type set.
impl Checker {
    pub fn is_valid(&mut self, t: Ty) -> bool {
        self.unalias(t) != INVALID
    }
    pub fn is_boolean(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_BOOLEAN)
    }
    pub fn is_integer(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_INTEGER)
    }
    pub fn is_unsigned(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_UNSIGNED)
    }
    pub fn is_float(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_FLOAT)
    }
    pub fn is_complex(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_COMPLEX)
    }
    pub fn is_numeric(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_NUMERIC)
    }
    pub fn is_string(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_STRING)
    }
    pub fn is_integer_or_float(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_INTEGER | IS_FLOAT)
    }
    pub fn is_const_type(&mut self, t: Ty) -> bool {
        self.is_basic(t, IS_CONST_TYPE)
    }
    pub fn is_basic(&mut self, t: Ty, info: u8) -> bool {
        let u = self.underlying(t);
        matches!(self.ty(u), Type::Basic(k, _) if k.info() & info != 0)
    }
    pub fn all_boolean(&mut self, t: Ty) -> bool {
        self.all_basic(t, IS_BOOLEAN)
    }
    pub fn all_integer(&mut self, t: Ty) -> bool {
        self.all_basic(t, IS_INTEGER)
    }
    pub fn all_unsigned(&mut self, t: Ty) -> bool {
        self.all_basic(t, IS_UNSIGNED)
    }
    pub fn all_numeric(&mut self, t: Ty) -> bool {
        self.all_basic(t, IS_NUMERIC)
    }
    pub fn all_string(&mut self, t: Ty) -> bool {
        self.all_basic(t, IS_STRING)
    }
    pub fn all_ordered(&mut self, t: Ty) -> bool {
        self.all_basic(t, IS_ORDERED)
    }
    pub fn all_numeric_or_string(&mut self, t: Ty) -> bool {
        self.all_basic(t, IS_NUMERIC | IS_STRING)
    }
    pub fn all_basic(&mut self, t: Ty, info: u8) -> bool {
        if !self.is_type_param(t) {
            return self.is_basic(t, info);
        }
        let terms = self.tparam_terms(t);
        !terms.is_empty() && terms.iter().all(|t| self.is_basic(t.typ, info))
    }
    /// Predeclared types, defined types and type parameters have names.
    pub fn has_name(&mut self, t: Ty) -> bool {
        let t = self.unalias(t);
        matches!(self.ty(t), Type::Basic(..) | Type::Named(_) | Type::TypeParam(_))
    }
    /// Not a defined type or type parameter; basic types count as literals.
    pub fn is_type_lit(&mut self, t: Ty) -> bool {
        let t = self.unalias(t);
        !matches!(self.ty(t), Type::Named(_) | Type::TypeParam(_))
    }
    pub fn is_typed(&self, t: Ty) -> bool {
        !self.is_untyped(t)
    }
    pub fn is_untyped(&self, t: Ty) -> bool {
        // Aliases and named types cannot denote untyped types.
        matches!(self.ty(t), Type::Basic(k, _) if k.info() & IS_UNTYPED != 0)
    }
    pub fn is_untyped_numeric(&self, t: Ty) -> bool {
        matches!(self.ty(t), Type::Basic(k, _) if k.info() & IS_UNTYPED != 0 && k.info() & IS_NUMERIC != 0)
    }
    /// Also true for type parameters.
    pub fn is_interface(&mut self, t: Ty) -> bool {
        let u = self.underlying(t);
        matches!(self.ty(u), Type::Interface(_))
    }
    pub fn is_non_type_param_interface(&mut self, t: Ty) -> bool {
        !self.is_type_param(t) && self.is_interface(t)
    }
    pub fn is_type_param(&mut self, t: Ty) -> bool {
        let t = self.unalias(t);
        matches!(self.ty(t), Type::TypeParam(_))
    }
    /// Is `t` a type parameter with an empty type set? Does not force the
    /// computation of the type set, so there may be false negatives.
    pub fn has_empty_typeset(&mut self, t: Ty) -> bool {
        let t = self.unalias(t);
        let Type::TypeParam(p) = self.ty(t) else { return false };
        let bound = p.bound;
        if bound.is_nil() {
            return false;
        }
        let u = self.safe_underlying(bound);
        matches!(self.ty(u), Type::Interface(Interface { tset: Some(s), .. }) if s.terms.is_empty())
    }
    /// Is `t` a generic, uninstantiated type (not a signature)?
    pub fn is_generic(&mut self, t: Ty) -> bool {
        if matches!(self.ty(t), Type::Alias(a) if !a.tparams.is_empty() && a.targs.is_empty()) {
            return true;
        }
        let n = self.as_named(t);
        n.is_some() && self.named(n).inst.is_none() && !self.named_type_params(n).is_empty()
    }
    pub fn comparable(&mut self, t: Ty) -> bool {
        self.comparable_type(t, true).is_none()
    }
    /// `comparableType`: `None` if comparable, else the reason (possibly empty).
    /// If `dynamic`, interfaces other than type parameters are always comparable.
    pub fn comparable_type(&mut self, t: Ty, dynamic: bool) -> Option<String> {
        self.comparable_type_seen(t, dynamic, &mut HashSet::default())
    }
    fn comparable_type_seen(&mut self, t: Ty, dynamic: bool, seen: &mut HashSet<Ty>) -> Option<String> {
        if !seen.insert(t) {
            return None;
        }
        let u = self.underlying(t);
        match self.ty(u) {
            // Invalid types are comparable, to avoid follow-on errors.
            Type::Basic(k, _) => (*k == BasicKind::UntypedNil).then(String::new),
            Type::Pointer(_) | Type::Chan { .. } => None,
            Type::Struct { fields, .. } => {
                for f in fields.clone().iter() {
                    let ft = self.obj_type(*f);
                    if self.comparable_type_seen(ft, dynamic, seen).is_some() {
                        return Some(format!("struct containing {} cannot be compared", self.ts(ft)));
                    }
                }
                None
            }
            Type::Array { elem, .. } => {
                let elem = *elem;
                self.comparable_type_seen(elem, dynamic, seen)?;
                Some(format!("{} cannot be compared", self.ts(t)))
            }
            Type::Interface(_) => {
                if dynamic && !self.is_type_param(t) {
                    return None;
                }
                let s = self.iface_type_set(u);
                if self.tset_is_comparable(&s, Some(seen)) {
                    return None;
                }
                Some(if s.terms.is_empty() { "empty type set" } else { "incomparable types in type set" }.into())
            }
            _ => Some(String::new()),
        }
    }
    /// Is each type of the set strictly comparable?
    pub fn tset_is_comparable(&mut self, s: &TypeSet, mut seen: Option<&mut HashSet<Ty>>) -> bool {
        if terms_is_all(&s.terms) {
            return s.comparable;
        }
        !s.terms.is_empty()
            && s.terms.iter().all(|t| match &mut seen {
                Some(seen) => self.comparable_type_seen(t.typ, false, seen).is_none(),
                None => self.comparable_type(t.typ, false).is_none(),
            })
    }
    /// Does `t` include the value nil?
    pub fn has_nil(&mut self, t: Ty) -> bool {
        let u = self.underlying(t);
        match self.ty(u) {
            Type::Basic(k, _) => *k == BasicKind::UnsafePointer,
            Type::Slice(_) | Type::Pointer(_) | Type::Signature(_) | Type::Map { .. } | Type::Chan { .. } => true,
            Type::Interface(_) => !self.is_type_param(t) || self.under_is(t, &mut |c, u| u.is_some() && c.has_nil(u)),
            _ => false,
        }
    }

    /// `Identical`
    pub fn identical(&mut self, x: Ty, y: Ty) -> bool {
        self.identical0(x, y, false, None)
    }
    /// `IdenticalIgnoreTags`
    pub fn identical_ignore_tags(&mut self, x: Ty, y: Ty) -> bool {
        self.identical0(x, y, true, None)
    }
    fn identical_vars(&mut self, x: &[ObjId], y: &[ObjId], ignore_tags: bool, p: Option<&IfacePair>) -> bool {
        x.len() == y.len()
            && x.iter().zip(y).all(|(v, w)| {
                let (v, w) = (self.obj_type(*v), self.obj_type(*w));
                self.identical0(v, w, ignore_tags, p)
            })
    }
    /// Are the fields alike, apart from their types? Used by unification too.
    pub fn same_field(&self, f: ObjId, g: ObjId) -> bool {
        let o = self.obj(g);
        self.is_embedded(f) == self.is_embedded(g) && self.same_id(f, o.pkg, &o.name, false)
    }
    // Corresponding changes belong into Unifier::nify.
    fn identical0(&mut self, x: Ty, y: Ty, ignore_tags: bool, p: Option<&IfacePair>) -> bool {
        let (x, y) = (self.unalias(x), self.unalias(y));
        if x == y {
            return true;
        }
        match (self.ty(x), self.ty(y)) {
            // byte and rune have handles of their own.
            (Type::Basic(a, _), Type::Basic(b, _)) => a == b,
            (Type::Array { len: m, elem: a }, Type::Array { len: n, elem: b }) => {
                // Unknown lengths (< 0) are due to errors reported elsewhere.
                let (m, n, a, b) = (*m, *n, *a, *b);
                (m < 0 || n < 0 || m == n) && self.identical0(a, b, ignore_tags, p)
            }
            (Type::Slice(a), Type::Slice(b)) | (Type::Pointer(a), Type::Pointer(b)) => {
                let (a, b) = (*a, *b);
                self.identical0(a, b, ignore_tags, p)
            }
            (Type::Struct { fields: a, tags: s }, Type::Struct { fields: b, tags: t }) => {
                if a.len() != b.len() {
                    return false;
                }
                let (a, b, s, t) = (a.clone(), b.clone(), s.clone(), t.clone());
                a.iter().zip(b.iter()).enumerate().all(|(i, (f, g))| {
                    let (ft, gt) = (self.obj_type(*f), self.obj_type(*g));
                    (ignore_tags || tag(&s, i) == tag(&t, i)) && self.same_field(*f, *g) && self.identical0(ft, gt, ignore_tags, p)
                })
            }
            (Type::Tuple(a), Type::Tuple(b)) => {
                let (a, b) = (a.clone(), b.clone());
                self.identical_vars(&a, &b, ignore_tags, p)
            }
            (Type::Signature(a), Type::Signature(b)) => {
                if a.tparams.len() != b.tparams.len() {
                    return false;
                }
                let (a, mut b) = (a.clone(), b.clone());
                if !a.tparams.is_empty() {
                    // Type parameters are identical modulo renaming: use those of x for y.
                    // Constraints must be identical after that.
                    let smap = make_subst_map(&b.tparams, &a.tparams);
                    for (s, t) in a.tparams.iter().zip(b.tparams.iter()) {
                        let (xbound, ybound) = (self.tparam(*s).bound, self.tparam(*t).bound);
                        let ybound = self.subst(0, ybound, &smap, Ty::NIL);
                        if !self.identical0(xbound, ybound, ignore_tags, p) {
                            return false;
                        }
                    }
                    b.params = self.subst_vars(0, &b.params, &smap);
                    b.results = self.subst_vars(0, &b.results, &smap);
                }
                a.variadic == b.variadic
                    && self.identical_vars(&a.params, &b.params, ignore_tags, p)
                    && self.identical_vars(&a.results, &b.results, ignore_tags, p)
            }
            (Type::Union(_), Type::Union(_)) => {
                let (a, b) = (self.compute_union_type_set(0, x), self.compute_union_type_set(0, y));
                self.terms_equal(&a.terms, &b.terms)
            }
            (Type::Interface(_), Type::Interface(_)) => {
                let (a, b) = (self.iface_type_set(x), self.iface_type_set(y));
                if a.comparable != b.comparable || !self.terms_equal(&a.terms, &b.terms) || a.methods.len() != b.methods.len() {
                    return false;
                }
                // Anonymous interfaces may be cyclic via method parameters. A pair
                // that is being compared already must be equal.
                let q = IfacePair { x, y, prev: p };
                q.seen()
                    || a.methods.iter().zip(&b.methods).all(|(f, g)| {
                        let (ft, gt) = (self.obj_type(*f), self.obj_type(*g));
                        self.obj_id(*f) == self.obj_id(*g) && self.identical0(ft, gt, ignore_tags, Some(&q))
                    })
            }
            (Type::Map { key: j, elem: a }, Type::Map { key: k, elem: b }) => {
                let (j, k, a, b) = (*j, *k, *a, *b);
                self.identical0(j, k, ignore_tags, p) && self.identical0(a, b, ignore_tags, p)
            }
            (Type::Chan { dir: d, elem: a }, Type::Chan { dir: e, elem: b }) => {
                let (d, e, a, b) = (*d, *e, *a, *b);
                d == e && self.identical0(a, b, ignore_tags, p)
            }
            (Type::Named(_), Type::Named(_)) => {
                let (a, b) = (self.named_type_args(x), self.named_type_args(y));
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(s, t)| self.identical(*s, *t)) && self.identical_origin(x, y)
            }
            _ => false,
        }
    }
    /// Do two Named types originate in the same declaration?
    pub fn identical_origin(&self, x: Ty, y: Ty) -> bool {
        self.named_obj(x) == self.named_obj(y)
    }
    pub fn identical_instance(&mut self, xorig: Ty, xargs: &[Ty], yorig: Ty, yargs: &[Ty]) -> bool {
        xargs.len() == yargs.len() && xargs.iter().zip(yargs).all(|(x, y)| self.identical(*x, *y)) && self.identical(xorig, yorig)
    }

    /// The type an untyped value gets by default. Untyped nil stays as it is.
    pub fn default_type(&self, t: Ty) -> Ty {
        match self.ty(t) {
            Type::Basic(BasicKind::UntypedBool, _) => BasicKind::Bool.ty(),
            Type::Basic(BasicKind::UntypedInt, _) => BasicKind::Int.ty(),
            Type::Basic(BasicKind::UntypedRune, _) => RUNE,
            Type::Basic(BasicKind::UntypedFloat, _) => BasicKind::Float64.ty(),
            Type::Basic(BasicKind::UntypedComplex, _) => BasicKind::Complex128.ty(),
            Type::Basic(BasicKind::UntypedString, _) => BasicKind::String.ty(),
            _ => t,
        }
    }
    /// The "larger" of two untyped numeric types (integer, rune, float, complex);
    /// NIL if the types differ otherwise.
    pub fn max_type(&self, x: Ty, y: Ty) -> Ty {
        if x == y {
            return x;
        }
        match (self.ty(x), self.ty(y)) {
            (Type::Basic(a, _), Type::Basic(b, _)) if self.is_untyped_numeric(x) && self.is_untyped_numeric(y) => {
                if a > b { x } else { y }
            }
            _ => Ty::NIL,
        }
    }
}

/// The tag of field `i`; trailing empty tags may be missing from the list.
pub fn tag(tags: &[String], i: usize) -> &str {
    tags.get(i).map_or("", |s| s)
}
