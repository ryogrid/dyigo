//! Port of types2/termlist.go. A term list is the union of its terms. It is in
//! normal form if all terms are disjoint. The empty list is the empty set.

use crate::types::*;

/// Does the list represent the set of all types?
pub fn terms_is_all(xl: &[Term]) -> bool {
    xl.iter().any(|x| x.typ.is_nil())
}

impl Checker {
    pub fn terms_string(&self, xl: &[Term]) -> String {
        if xl.is_empty() {
            return "∅".into();
        }
        xl.iter().map(|x| self.term_string(*x)).collect::<Vec<_>>().join(" | ")
    }
    /// The normal form of `xl`.
    pub fn terms_norm(&mut self, xl: &[Term]) -> Vec<Term> {
        let mut used = vec![false; xl.len()];
        let mut rl = vec![];
        for i in 0..xl.len() {
            if used[i] {
                continue;
            }
            let mut xi = xl[i];
            for j in i + 1..xl.len() {
                if used[j] {
                    continue;
                }
                if let (u, None) = self.term_union(xi, xl[j]) {
                    // The set of all types swallows all others; continuing could
                    // leave other terms next to it.
                    if u.typ.is_nil() {
                        return vec![Term::ALL];
                    }
                    xi = u;
                    used[j] = true;
                }
            }
            rl.push(xi);
        }
        rl
    }
    pub fn terms_union(&mut self, xl: &[Term], yl: &[Term]) -> Vec<Term> {
        self.terms_norm(&[xl, yl].concat())
    }
    pub fn terms_intersect(&mut self, xl: &[Term], yl: &[Term]) -> Vec<Term> {
        let mut rl = vec![];
        for x in xl {
            for y in yl {
                rl.extend(self.term_intersect(*x, *y));
            }
        }
        self.terms_norm(&rl)
    }
    /// Do both represent the same type set?
    pub fn terms_equal(&mut self, xl: &[Term], yl: &[Term]) -> bool {
        self.terms_subset_of(xl, yl) && self.terms_subset_of(yl, xl)
    }
    /// t ∈ xl
    pub fn terms_include(&mut self, xl: &[Term], t: Ty) -> bool {
        xl.iter().any(|x| self.term_includes(*x, t))
    }
    /// xl ⊆ yl
    pub fn terms_subset_of(&mut self, xl: &[Term], yl: &[Term]) -> bool {
        xl.iter().all(|x| yl.iter().any(|y| self.term_subset_of(*x, *y)))
    }
}
