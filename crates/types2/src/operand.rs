//! Port of types2/operand.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn composite_kind(&mut self, typ: Ty) -> String {
        todo!()
    }
    /// Describes an operand in messages (`%s` of an operand).
    pub fn os(&self, x: &Operand) -> String {
        todo!()
    }
    /// `x.assignableTo(check, T, cause)`
    pub fn assignable_to(&mut self, x: &Operand, t: Ty, cause: &mut String) -> bool {
        todo!()
    }
    /// `x.isNil()`
    pub fn operand_is_nil(&self, x: &Operand) -> bool {
        todo!()
    }
}
