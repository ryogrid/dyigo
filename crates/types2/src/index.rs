//! Port of types2/index.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn index_expr(&mut self, x: &mut Operand, e: E) -> bool {
        todo!()
    }
    pub fn slice_expr(&mut self, x: &mut Operand, e: E) {
        todo!()
    }
    pub fn single_index(&mut self, e: E) -> E {
        todo!()
    }
    pub fn index(&mut self, index: E, max: i64) -> (Ty, i64) {
        todo!()
    }
}
