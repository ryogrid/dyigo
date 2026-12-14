//! Port of types2/conversions.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn conversion(&mut self, x: &mut Operand, t: Ty) {
        todo!()
    }
    pub fn is_uintptr(&mut self, typ: Ty) -> bool {
        todo!()
    }
    pub fn is_unsafe_pointer(&mut self, typ: Ty) -> bool {
        todo!()
    }
    pub fn is_pointer(&mut self, typ: Ty) -> bool {
        todo!()
    }
    pub fn is_bytes_or_runes(&mut self, typ: Ty) -> bool {
        todo!()
    }
    /// `x.convertibleTo(check, T, cause)`
    pub fn convertible_to(&mut self, x: &Operand, t: Ty, cause: &mut String) -> bool {
        todo!()
    }
}
