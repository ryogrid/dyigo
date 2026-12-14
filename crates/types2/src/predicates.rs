//! Port of types2/predicates.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn is_valid(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_boolean(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_integer(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_unsigned(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_float(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_complex(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_numeric(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_string(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_integer_or_float(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_const_type(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_basic(&mut self, t: Ty, info: u8) -> bool {
        todo!()
    }
    pub fn all_boolean(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn all_integer(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn all_unsigned(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn all_numeric(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn all_string(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn all_ordered(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn all_numeric_or_string(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn all_basic(&mut self, t: Ty, info: u8) -> bool {
        todo!()
    }
    pub fn has_name(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_type_lit(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_typed(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_untyped(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_untyped_numeric(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_interface(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_non_type_param_interface(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_type_param(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn has_empty_typeset(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn is_generic(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn comparable(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn has_nil(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn identical_origin(&mut self, x: Ty, y: Ty) -> bool {
        todo!()
    }
    pub fn identical_instance(&mut self, xorig: Ty, xargs: &[Ty], yorig: Ty, yargs: &[Ty]) -> bool {
        todo!()
    }
    pub fn default_type(&mut self, t: Ty) -> Ty {
        todo!()
    }
    pub fn max_type(&mut self, x: Ty, y: Ty) -> Ty {
        todo!()
    }
    /// `Identical`
    pub fn identical(&mut self, x: Ty, y: Ty) -> bool {
        todo!()
    }
    /// `IdenticalIgnoreTags`
    pub fn identical_ignore_tags(&mut self, x: Ty, y: Ty) -> bool {
        todo!()
    }
    /// `comparableType`: `None` if comparable, else the reason (possibly empty).
    pub fn comparable_type(&mut self, t: Ty, dynamic: bool) -> Option<String> {
        todo!()
    }
}
