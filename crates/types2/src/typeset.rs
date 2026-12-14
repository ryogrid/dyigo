//! Port of types2/typeset.go.

use crate::errors::ErrorDesc;
use crate::termlist::terms_is_all;
use crate::types::*;
use crate::version::{GO1_14, GO1_18};
use dyigo_syntax::Pos;
use dyigo_syntax::hash::HashMap;
use std::rc::Rc;

/// Avoids excessive checking times due to the quadratic term list operations.
pub const MAX_TERM_COUNT: usize = 100;

impl TypeSet {
    /// The type set of the empty interface.
    pub fn top() -> TypeSet {
        TypeSet { methods: vec![], terms: vec![Term::ALL], comparable: false }
    }
    /// The (empty) type set of a union with an error. It is told from other
    /// empty sets by `comparable`, which those never have set.
    fn invalid() -> TypeSet {
        TypeSet { methods: vec![], terms: vec![], comparable: true }
    }
    fn is_invalid(&self) -> bool {
        self.comparable && self.terms.is_empty()
    }
    /// Are there specific types, i.e. is this neither empty nor all types?
    pub fn has_terms(&self) -> bool {
        !self.terms.is_empty() && !terms_is_all(&self.terms)
    }
}

/// Collects the methods of an interface, which must have different ids.
#[derive(Default)]
struct MethodCollector {
    seen: HashMap<String, (ObjId, Pos)>,
    all: Vec<ObjId>,
}

impl Checker {
    pub fn tset_is_empty(&self, s: &TypeSet) -> bool {
        s.terms.is_empty()
    }
    /// Is this the set of all types (that of the empty interface)?
    pub fn tset_is_all(&self, s: &TypeSet) -> bool {
        self.tset_is_method_set(s) && s.methods.is_empty()
    }
    /// Is the set fully described by its methods?
    pub fn tset_is_method_set(&self, s: &TypeSet) -> bool {
        !s.comparable && terms_is_all(&s.terms)
    }
    pub fn tset_lookup_method(&self, s: &TypeSet, pkg: PkgId, name: &str, fold_case: bool) -> (isize, ObjId) {
        self.method_index(&s.methods, pkg, name, fold_case)
    }
    pub fn tset_has_terms(&self, s: &TypeSet) -> bool {
        s.has_terms()
    }
    pub fn tset_subset_of(&mut self, s1: &TypeSet, s2: &TypeSet) -> bool {
        self.terms_subset_of(&s1.terms, &s2.terms)
    }
    /// The specific types with their underlying types, or just (NIL, NIL) (`all`).
    pub fn tset_pairs(&mut self, s: &TypeSet) -> Vec<(Ty, Ty)> {
        if !s.has_terms() {
            return vec![(Ty::NIL, Ty::NIL)];
        }
        // The type of a ~t term is its own underlying type.
        s.terms.iter().map(|t| (t.typ, if t.tilde { self.unalias(t.typ) } else { self.underlying(t.typ) })).collect()
    }

    /// The type set of an interface, computed on first use. `pos` is 0 if unknown.
    pub fn compute_interface_type_set(&mut self, pos: Pos, ityp: Ty) -> Rc<TypeSet> {
        let it = self.iface(ityp);
        if let Some(s) = &it.tset {
            return s.clone();
        }
        // Don't store a partial type set if the interface is not set up yet.
        if !it.complete {
            return Rc::new(TypeSet::top());
        }
        let (methods, embeddeds, embed_pos) = (it.methods.clone(), it.embeddeds.clone(), it.embed_pos.clone());
        let _ = pos; // only for tracing in the oracle
        // Infinitely expanding interfaces are detected by valid_type; here this
        // just prevents infinite recursion.
        self.iface_mut(ityp).tset = Some(Rc::new(TypeSet::top()));

        let mut mc = MethodCollector::default();
        for m in methods {
            self.add_method(&mut mc, self.obj(m).pos, m, true);
        }

        let mut all_terms = vec![Term::ALL];
        let mut all_comparable = false;
        for (i, typ) in embeddeds.into_iter().enumerate() {
            // No position, no version check.
            let pos = embed_pos.get(i).copied().unwrap_or(0);
            let check_version = pos != 0 && !self.allow_version(GO1_18);
            let (terms, comparable);
            let u = self.underlying(typ);
            match self.ty(u) {
                Type::Interface(_) => {
                    let tset = self.compute_interface_type_set(pos, u);
                    // If typ is local, an error was already reported where it is declared.
                    if check_version && self.is_imported_constraint(typ) {
                        let what = format!("embedding constraint interface {}", self.ts(typ));
                        self.verify_version(pos, GO1_18, &what);
                        continue;
                    }
                    comparable = tset.comparable;
                    // Methods are reported at the embedding position.
                    for m in &tset.methods {
                        self.add_method(&mut mc, pos, *m, false);
                    }
                    terms = tset.terms.clone();
                }
                Type::Union(_) => {
                    if check_version {
                        let what = format!("embedding interface element {}", self.ts(u));
                        self.verify_version(pos, GO1_18, &what);
                        continue;
                    }
                    let tset = self.compute_union_type_set(pos, u);
                    if tset.is_invalid() {
                        continue;
                    }
                    comparable = false;
                    terms = tset.terms.clone();
                }
                // Used before it is set up, which only happens after errors. Try again later.
                Type::Nil => {
                    self.iface_mut(ityp).tset = None;
                    return Rc::new(TypeSet::top());
                }
                _ => {
                    if u == INVALID {
                        continue;
                    }
                    if check_version {
                        let what = format!("embedding non-interface type {}", self.ts(typ));
                        self.verify_version(pos, GO1_18, &what);
                        continue;
                    }
                    comparable = false;
                    terms = vec![Term { tilde: false, typ }];
                }
            }
            // Only embedded interfaces add methods, so it suffices to intersect the terms.
            (all_terms, all_comparable) = self.intersect_term_lists(&all_terms, all_comparable, &terms, comparable);
        }

        let mut methods = mc.all;
        self.sort_methods(&mut methods);
        let tset = Rc::new(TypeSet { methods, terms: all_terms, comparable: all_comparable });
        self.iface_mut(ityp).tset = Some(tset.clone());
        tset
    }
    fn add_method(&mut self, mc: &mut MethodCollector, pos: Pos, m: ObjId, explicit: bool) {
        let id = self.obj_id(m);
        let Some(&(other, other_pos)) = mc.seen.get(&id) else {
            mc.seen.insert(id, (m, pos));
            mc.all.push(m);
            return;
        };
        let duplicate = move |c: &mut Checker| {
            let name = c.name(m);
            let mut err = ErrorDesc::new();
            err.addf(pos, format!("duplicate method {name}"));
            err.addf(other_pos, format!("other declaration of method {name}"));
            c.report(err);
        };
        if explicit {
            return duplicate(self);
        }
        // Identical methods may be embedded repeatedly since Go 1.14. Compare
        // the signatures when all types are known.
        self.later(move |c| {
            let (x, y) = (c.obj_type(m), c.obj_type(other));
            if pos != 0 && !c.allow_version(GO1_14) || !c.identical(x, y) {
                duplicate(c);
            }
        });
    }

    /// Intersects two term lists with their comparable bits, which are only
    /// valid for the set of all types.
    pub fn intersect_term_lists(&mut self, xterms: &[Term], xcomp: bool, yterms: &[Term], ycomp: bool) -> (Vec<Term>, bool) {
        let mut terms = self.terms_intersect(xterms, yterms);
        let mut comp = xcomp || ycomp;
        if comp && !terms_is_all(&terms) {
            terms.retain(|t| self.comparable_type(t.typ, false).is_none());
            comp = false;
        }
        (terms, comp)
    }
    pub fn sort_methods(&self, list: &mut [ObjId]) {
        list.sort_by(|a, b| self.obj_cmp(*a, *b));
    }

    /// The type set of a union; empty if the union has too many terms.
    pub fn compute_union_type_set(&mut self, pos: Pos, utyp: Ty) -> Rc<TypeSet> {
        if let Some(s) = self.union_type_sets.get(&utyp) {
            return s.clone();
        }
        let Type::Union(uterms) = self.ty(utyp) else { panic!("not a union") };
        let uterms = uterms.clone();
        // Avoids infinite recursion.
        self.union_type_sets.insert(utyp, Rc::new(TypeSet { methods: vec![], terms: vec![], comparable: false }));

        let mut all = vec![];
        for t in uterms.iter() {
            let u = self.underlying(t.typ);
            let terms = if matches!(self.ty(u), Type::Interface(_)) {
                self.compute_interface_type_set(pos, u).terms.clone()
            } else if u == INVALID {
                continue;
            } else if t.tilde && !self.identical(t.typ, u) {
                vec![] // no type has the underlying type t.typ
            } else {
                vec![*t]
            };
            all = self.terms_union(&all, &terms);
            if all.len() > MAX_TERM_COUNT {
                self.error(pos, format!("cannot handle more than {MAX_TERM_COUNT} union terms (implementation limitation)"));
                all.clear();
                let s = Rc::new(TypeSet::invalid());
                self.union_type_sets.insert(utyp, s.clone());
                return s;
            }
        }
        let s = Rc::new(TypeSet { methods: vec![], terms: all, comparable: false });
        self.union_type_sets.insert(utyp, s.clone());
        s
    }
}
