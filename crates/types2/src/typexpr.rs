//! Port of types2/typexpr.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn ident(&mut self, x: &mut Operand, e: &'static Ident, want_type: bool) {
        todo!()
    }
    pub fn typ(&mut self, e: E) -> Ty {
        todo!()
    }
    pub fn var_type(&mut self, e: E) -> Ty {
        todo!()
    }
    pub fn valid_var_type(&mut self, e: E, typ: Ty) {
        todo!()
    }
    pub fn declared_type(&mut self, e: E, def: ObjId) -> Ty {
        todo!()
    }
    pub fn generic_type(&mut self, e: E, cause: &mut String) -> Ty {
        todo!()
    }
    pub fn go_type_name(&mut self, typ: Ty) -> String {
        todo!()
    }
    pub fn typ_internal(&mut self, e0: E, def: ObjId) -> Ty {
        todo!()
    }
    pub fn instantiated_type(&mut self, x: E, xlist: &[E]) -> Ty {
        todo!()
    }
    pub fn array_length(&mut self, e: E) -> i64 {
        todo!()
    }
    pub fn type_list(&mut self, list: &[E]) -> Vec<Ty> {
        todo!()
    }
}
