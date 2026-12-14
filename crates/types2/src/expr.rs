//! Port of types2/expr.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn op_pos(&mut self, x: E) -> Pos {
        todo!()
    }
    pub fn op_name(&mut self, x: E) -> String {
        todo!()
    }
    pub fn unary(&mut self, x: &mut Operand, e: E) {
        todo!()
    }
    pub fn chan_elem(&mut self, pos: Pos, x: &mut Operand, recv: bool) -> Ty {
        todo!()
    }
    pub fn is_shift(&mut self, op: BinOp) -> bool {
        todo!()
    }
    pub fn is_comparison(&mut self, op: BinOp) -> bool {
        todo!()
    }
    pub fn update_expr_type(&mut self, x: E, typ: Ty, final_: bool) {
        todo!()
    }
    pub fn update_expr_val(&mut self, x: E, val: &Const) {
        todo!()
    }
    pub fn comparison(&mut self, x: &mut Operand, y: &mut Operand, op: BinOp, switch_case: bool) {
        todo!()
    }
    pub fn incomparable_cause(&mut self, typ: Ty) -> String {
        todo!()
    }
    pub fn shift(&mut self, x: &mut Operand, y: &mut Operand, e: E, op: BinOp) {
        todo!()
    }
    pub fn binary(&mut self, x: &mut Operand, e: E, lhs: E, rhs: E, op: BinOp) {
        todo!()
    }
    pub fn match_types(&mut self, x: &mut Operand, y: &mut Operand) {
        todo!()
    }
    pub fn new_target(&mut self, typ: Ty, desc: &str) -> Option<&Target> {
        todo!()
    }
    pub fn raw_expr(&mut self, t: Option<&Target>, x: &mut Operand, e: E, hint: Ty, allow_generic: bool) -> ExprClass {
        todo!()
    }
    pub fn non_generic(&mut self, t: Option<&Target>, x: &mut Operand) {
        todo!()
    }
    pub fn expr_internal(&mut self, t: Option<&Target>, x: &mut Operand, e: E, hint: Ty) -> ExprClass {
        todo!()
    }
    pub fn type_assertion(&mut self, e: E, x: &mut Operand, t: Ty, type_switch: bool) {
        todo!()
    }
    pub fn expr(&mut self, t: Option<&Target>, x: &mut Operand, e: E) {
        todo!()
    }
    pub fn generic_expr(&mut self, x: &mut Operand, e: E, hint: Ty) {
        todo!()
    }
    pub fn multi_expr(&mut self, e: E, allow_comma_ok: bool) -> (Vec<Operand>, bool) {
        todo!()
    }
    pub fn nth(&mut self, n: isize, what: &str) -> String {
        todo!()
    }
    pub fn expr_or_type(&mut self, x: &mut Operand, e: E, allow_generic: bool) {
        todo!()
    }
    pub fn exclude(&mut self, x: &mut Operand, modeset: usize) {
        todo!()
    }
    pub fn single_value(&mut self, x: &mut Operand) {
        todo!()
    }
    /// `implicitTypeAndValue`: the type (NIL if none) and value an untyped operand would get.
    pub fn implicit_type_and_value(&mut self, x: &mut Operand, target: Ty) -> Result<(Ty, Option<Const>), ConvError> {
        todo!()
    }
}

/// Why a constant conversion failed (the error codes that callers distinguish).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConvError {
    Truncated,
    Overflow,
    Other,
}
