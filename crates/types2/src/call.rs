//! Port of types2/call.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn func_inst(&mut self, t: Option<&Target>, pos: Pos, x: &mut Operand, inst: E, infer: bool) -> Vec<Ty> {
        todo!()
    }
    pub fn instantiate_signature(&mut self, pos: Pos, expr: E, typ: Ty, targs: &[Ty], xlist: &[E]) -> Ty {
        todo!()
    }
    pub fn call_expr(&mut self, x: &mut Operand, call: E) -> ExprClass {
        todo!()
    }
    pub fn expr_list(&mut self, elist: &[E]) -> Vec<Operand> {
        todo!()
    }
    pub fn generic_expr_list(&mut self, elist: &[E]) -> (Vec<Operand>, Vec<Vec<Ty>>) {
        todo!()
    }
    pub fn arguments(&mut self, call: E, sig: Ty, targs: &[Ty], xlist: &[E], args: &mut Vec<Operand>, atargs: &mut Vec<Vec<Ty>>) -> Ty {
        todo!()
    }
    pub fn selector(&mut self, x: &mut Operand, e: E, want_type: bool) {
        todo!()
    }
    pub fn use_(&mut self, args: &[E]) -> bool {
        todo!()
    }
    pub fn use_lhs(&mut self, args: &[E]) -> bool {
        todo!()
    }
    pub fn use_n(&mut self, args: &[E], lhs: bool) -> bool {
        todo!()
    }
    pub fn use1(&mut self, e: E, lhs: bool) -> bool {
        todo!()
    }
}
