//! Port of types2/union.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn new_union(&mut self, terms: Vec<Term>) -> Ty {
        todo!()
    }
    pub fn overlapping_term(&mut self, terms: Vec<Term>, y: Term) -> isize {
        todo!()
    }
    pub fn flatten_union(&mut self, list: &[E], x: E) -> Vec<E> {
        todo!()
    }
    /// `parseUnion`
    pub fn parse_union(&mut self, e: E) -> Ty {
        todo!()
    }
}
