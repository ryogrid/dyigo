//! Port of types2/union.go.

use crate::constant::Const;
use crate::types::*;
use crate::typeset::MAX_TERM_COUNT;
use dyigo_syntax::ast::*;

impl Checker {
    pub fn new_union(&mut self, terms: Vec<Term>) -> Ty {
        assert!(!terms.is_empty(), "empty union");
        self.new_type(Type::Union(terms.into()))
    }
    /// `parseUnion`: the type of a constraint element, which is a Union unless
    /// it is a single type without tilde. INVALID for some errors.
    pub fn parse_union(&mut self, e: E) -> Ty {
        let (mut blist, mut tlist) = (vec![], vec![]);
        flatten_union(e, &mut blist, &mut tlist);

        let mut terms: Vec<Term> = vec![];
        let mut u = Ty::NIL;
        for (i, x) in tlist.iter().enumerate() {
            let term = self.parse_tilde(x);
            if tlist.len() == 1 && !term.tilde {
                return term.typ; // all relevant checks were done
            }
            if terms.len() >= MAX_TERM_COUNT {
                if self.is_valid(u) {
                    self.error(x.start(), format!("cannot handle more than {MAX_TERM_COUNT} union terms (implementation limitation)"));
                    u = INVALID;
                }
            } else {
                terms.push(term);
                u = self.new_union(terms.clone());
            }
            if i > 0 {
                self.record_type_and_value(blist[i - 1], Mode::TypExpr, u, &Const::Unknown);
            }
        }
        if !self.is_valid(u) {
            return u;
        }
        // Types must be set up to check the terms.
        self.later(move |c| c.check_union_terms(&terms, &tlist));
        u
    }
    fn check_union_terms(&mut self, terms: &[Term], tlist: &[E]) {
        for (i, t) in terms.iter().enumerate() {
            if !self.is_valid(t.typ) {
                continue;
            }
            let pos = tlist[i].start();
            let u = self.underlying(t.typ);
            let is_iface = matches!(self.ty(u), Type::Interface(_));
            if t.tilde {
                if is_iface {
                    self.error(pos, format!("invalid use of ~ ({} is an interface)", self.ts(t.typ)));
                    continue;
                }
                if !self.identical(u, t.typ) {
                    self.error(pos, format!("invalid use of ~ (underlying type of {} is {})", self.ts(t.typ), self.ts(u)));
                    continue;
                }
            }
            // Single embedded interfaces are fine and don't get here.
            if is_iface {
                let tset = self.iface_type_set(u);
                let s = self.term_string(*t);
                if !tset.methods.is_empty() {
                    self.error(pos, format!("cannot use {s} in union ({s} contains methods)"));
                } else if t.typ == self.comparable_type {
                    self.error(pos, "cannot use comparable in union");
                } else if tset.comparable {
                    self.error(pos, format!("cannot use {s} in union ({s} embeds comparable)"));
                }
                continue; // interfaces may overlap
            }
            if let Some(x) = self.overlapping_term(&terms[..i], *t) {
                self.soft_error(pos, format!("overlapping terms {} and {}", self.term_string(*t), self.term_string(x)));
            }
        }
    }
    fn parse_tilde(&mut self, tx: E) -> Term {
        let (x, tilde) = match &tx.kind {
            ExprKind::Unary(UnOp::Tilde, x) => (&**x, true),
            _ => (tx, false),
        };
        let mut typ = self.typ(x);
        // Embedding type parameters is not permitted.
        if self.is_type_param(typ) {
            if tilde {
                self.error(x.start(), format!("type in term {} cannot be a type parameter", self.es(tx)));
            } else {
                self.error(x.start(), "term cannot be a type parameter");
            }
            typ = INVALID;
        }
        let term = Term { tilde, typ };
        if tilde {
            let u = self.new_union(vec![term]);
            self.record_type_and_value(tx, Mode::TypExpr, u, &Const::Unknown);
        }
        term
    }
    /// The first of `terms` that is not disjoint from `y`. Interfaces are ignored.
    pub fn overlapping_term(&mut self, terms: &[Term], y: Term) -> Option<Term> {
        terms.iter().copied().find(|x| !self.is_interface(x.typ) && !self.term_disjoint(*x, y))
    }
}

/// Splits `A | B | C` into the binary expressions and the leaves.
fn flatten_union(x: E, blist: &mut Vec<E>, tlist: &mut Vec<E>) {
    let mut x = x;
    if let ExprKind::Binary(BinOp::Or, l, r) = &x.kind {
        flatten_union(l, blist, tlist);
        blist.push(x);
        x = r;
    }
    tlist.push(x);
}
