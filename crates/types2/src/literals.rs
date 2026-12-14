//! Port of types2/literals.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn lang_compat(&mut self, lit: E) {
        todo!()
    }
    pub fn basic_lit(&mut self, x: &mut Operand, e: E) {
        todo!()
    }
    pub fn func_lit(&mut self, x: &mut Operand, e: E) {
        todo!()
    }
    pub fn composite_lit(&mut self, x: &mut Operand, e: E, hint: Ty) {
        todo!()
    }
    pub fn indexed_elts(&mut self, elts: &[E], typ: Ty, length: i64) -> i64 {
        todo!()
    }
}
