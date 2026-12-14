//! Port of types2/assignments.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn assignment(&mut self, x: &mut Operand, t: Ty, context: &str) {
        todo!()
    }
    pub fn init_const(&mut self, lhs: ObjId, x: &mut Operand) {
        todo!()
    }
    pub fn init_var(&mut self, lhs: ObjId, x: &mut Operand, context: &str) {
        todo!()
    }
    pub fn lhs_var(&mut self, lhs: E) -> Ty {
        todo!()
    }
    pub fn assign_var(&mut self, lhs: E, rhs: E, x: &mut Operand, context: &str) {
        todo!()
    }
    pub fn operand_types(&mut self, list: &mut Vec<Operand>) -> Vec<Ty> {
        todo!()
    }
    pub fn var_types(&mut self, list: &[ObjId]) -> Vec<Ty> {
        todo!()
    }
    pub fn types_summary(&mut self, list: &[Ty], variadic: bool, has_dots: bool) -> String {
        todo!()
    }
    pub fn measure(&mut self, x: isize, unit: &str) -> String {
        todo!()
    }
    pub fn assign_error(&mut self, rhs: &[E], l: isize, r: isize) {
        todo!()
    }
    pub fn return_error(&mut self, at: Pos, lhs: &[ObjId], rhs: &mut Vec<Operand>) {
        todo!()
    }
    pub fn init_vars(&mut self, lhs: &[ObjId], orig_rhs: &[E], return_stmt: &'static Stmt) {
        todo!()
    }
    pub fn assign_vars(&mut self, lhs: &[E], orig_rhs: &[E]) {
        todo!()
    }
    pub fn short_var_decl(&mut self, pos: Pos, lhs: &[E], rhs: &[E]) {
        todo!()
    }
}
