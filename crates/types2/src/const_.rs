//! Port of types2/const.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn overflow(&mut self, x: &mut Operand, op_pos: Pos) {
        todo!()
    }
    pub fn fits_float32(&mut self, x: &Const) -> bool {
        todo!()
    }
    pub fn round_float32(&mut self, x: &Const) -> Const {
        todo!()
    }
    pub fn fits_float64(&mut self, x: &Const) -> bool {
        todo!()
    }
    pub fn round_float64(&mut self, x: &Const) -> Const {
        todo!()
    }
    pub fn representable(&mut self, x: &mut Operand, typ: Ty) {
        todo!()
    }
    pub fn convert_untyped(&mut self, x: &mut Operand, target: Ty) {
        todo!()
    }
    /// `representableConst`: the value rounded to the type, if representable.
    pub fn representable_const(&mut self, x: &Const, typ: BasicKind) -> Option<Const> {
        todo!()
    }
}
