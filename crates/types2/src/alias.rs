//! Port of types2/alias.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn alias_origin(&mut self, a: Ty) -> Ty {
        todo!()
    }
    pub fn alias_type_params(&mut self, a: Ty) -> TyList {
        todo!()
    }
    pub fn alias_type_args(&mut self, a: Ty) -> TyList {
        todo!()
    }
    pub fn alias_rhs(&mut self, a: Ty) -> Ty {
        todo!()
    }
    pub fn unalias(&mut self, a0: Ty) -> Ty {
        todo!()
    }
    pub fn as_named(&mut self, t: Ty) -> Ty {
        todo!()
    }
    pub fn new_alias(&mut self, obj: ObjId, rhs: Ty) -> Ty {
        todo!()
    }
    pub fn new_alias_instance(&mut self, pos: Pos, orig: Ty, targs: &[Ty], expanding: Ty) -> Ty {
        todo!()
    }
    pub fn alias_cleanup(&mut self, a: Ty) {
        todo!()
    }
}
