//! Port of types2/typeterm.go. A term stands for an elementary type set:
//! all types (`typ` is NIL), one type T, or all types with underlying type t
//! (`tilde`). The empty set is represented by the absence of a term.

use crate::types::*;
use crate::typestring::{Qualifier, TypeWriter};

impl Term {
    /// The set of all types.
    pub const ALL: Term = Term { tilde: false, typ: Ty::NIL };
}

impl Checker {
    /// `%s` of a term.
    pub fn term_string(&self, t: Term) -> String {
        if t.typ.is_nil() {
            return "𝓤".into();
        }
        // The oracle prints terms without the checker's qualifier.
        let mut w = TypeWriter::new(self, Qualifier::Full);
        w.typ(t.typ);
        format!("{}{}", if t.tilde { "~" } else { "" }, w.buf)
    }
    /// x ∪ y: one or two terms.
    pub fn term_union(&mut self, x: Term, y: Term) -> (Term, Option<Term>) {
        if x.typ.is_nil() {
            return (x, None);
        }
        if y.typ.is_nil() {
            return (y, None);
        }
        if self.term_disjoint(x, y) {
            return (x, Some(y));
        }
        // ~t ∪ T == ~t
        (if x.tilde || !y.tilde { x } else { y }, None)
    }
    /// x ∩ y
    pub fn term_intersect(&mut self, x: Term, y: Term) -> Option<Term> {
        if x.typ.is_nil() {
            return Some(y);
        }
        if y.typ.is_nil() {
            return Some(x);
        }
        if self.term_disjoint(x, y) {
            return None;
        }
        // ~t ∩ T == T
        Some(if !x.tilde || y.tilde { x } else { y })
    }
    /// t ∈ x
    pub fn term_includes(&mut self, x: Term, t: Ty) -> bool {
        if x.typ.is_nil() {
            return true;
        }
        let u = if x.tilde { self.underlying(t) } else { t };
        self.identical(x.typ, u)
    }
    /// x ⊆ y
    pub fn term_subset_of(&mut self, x: Term, y: Term) -> bool {
        if y.typ.is_nil() {
            return true;
        }
        if x.typ.is_nil() || self.term_disjoint(x, y) {
            return false;
        }
        // ~t ⊆ T == false
        !x.tilde || y.tilde
    }
    /// x ∩ y == ∅, for terms other than the set of all types.
    pub fn term_disjoint(&mut self, x: Term, y: Term) -> bool {
        let ux = if y.tilde { self.underlying(x.typ) } else { x.typ };
        let uy = if x.tilde { self.underlying(y.typ) } else { y.typ };
        !self.identical(ux, uy)
    }
}
