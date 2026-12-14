//! Port of types2/typeset.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn tset_is_empty(&mut self, s: &TypeSet) -> bool {
        todo!()
    }
    pub fn tset_is_all(&mut self, s: &TypeSet) -> bool {
        todo!()
    }
    pub fn tset_is_method_set(&mut self, s: &TypeSet) -> bool {
        todo!()
    }
    pub fn tset_lookup_method(&mut self, s: &TypeSet, pkg: PkgId, name: &str, fold_case: bool) -> (isize, ObjId) {
        todo!()
    }
    pub fn tset_has_terms(&mut self, s: &TypeSet) -> bool {
        todo!()
    }
    pub fn tset_subset_of(&mut self, s1: &TypeSet, s2: &TypeSet) -> bool {
        todo!()
    }
    pub fn intersect_term_lists(&mut self, xterms: &[Term], xcomp: bool, yterms: &[Term], ycomp: bool) -> (Vec<Term>, bool) {
        todo!()
    }
    pub fn compare_func(&mut self, a: ObjId, b: ObjId) -> isize {
        todo!()
    }
    pub fn sort_methods(&mut self, list: &[ObjId]) {
        todo!()
    }
    pub fn assert_sorted_methods(&mut self, list: &[ObjId]) {
        todo!()
    }
    pub fn compute_interface_type_set(&mut self, pos: Pos, ityp: Ty) -> Rc<TypeSet> {
        todo!()
    }
    pub fn compute_union_type_set(&mut self, pos: Pos, utyp: Ty) -> Rc<TypeSet> {
        todo!()
    }
}
