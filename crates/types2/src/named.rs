//! Port of types2/named.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn named_unpack(&mut self, n: Ty) -> Ty {
        todo!()
    }
    pub fn new_named(&mut self, obj: ObjId, from_rhs: Ty, methods: &[ObjId]) -> Ty {
        todo!()
    }
    pub fn new_named_instance(&mut self, pos: Pos, orig: Ty, targs: &[Ty], expanding: Ty) -> Ty {
        todo!()
    }
    pub fn named_cleanup(&mut self, n: Ty) {
        todo!()
    }
    pub fn named_obj(&mut self, t: Ty) -> ObjId {
        todo!()
    }
    pub fn named_origin(&mut self, t: Ty) -> Ty {
        todo!()
    }
    pub fn named_type_params(&mut self, t: Ty) -> TyList {
        todo!()
    }
    pub fn named_set_type_params(&mut self, t: Ty, tparams: &[Ty]) {
        todo!()
    }
    pub fn named_type_args(&mut self, t: Ty) -> TyList {
        todo!()
    }
    pub fn named_num_methods(&mut self, t: Ty) -> isize {
        todo!()
    }
    pub fn named_method(&mut self, t: Ty, i: isize) -> ObjId {
        todo!()
    }
    pub fn named_expand_method(&mut self, t: Ty, i: isize) -> ObjId {
        todo!()
    }
    pub fn named_set_underlying(&mut self, t: Ty, u: Ty) {
        todo!()
    }
    pub fn named_add_method(&mut self, t: Ty, m: ObjId) {
        todo!()
    }
    pub fn named_method_index(&mut self, t: Ty, name: &str, fold_case: bool) -> isize {
        todo!()
    }
    pub fn named_rhs(&mut self, n: Ty) -> Ty {
        todo!()
    }
    pub fn named_resolve_underlying(&mut self, n: Ty) {
        todo!()
    }
    pub fn named_lookup_method(&mut self, n: Ty, pkg: PkgId, name: &str, fold_case: bool) -> (isize, ObjId) {
        todo!()
    }
    pub fn named_expand_rhs(&mut self, n: Ty) -> Ty {
        todo!()
    }
    pub fn safe_underlying(&mut self, typ: Ty) -> Ty {
        todo!()
    }
}
