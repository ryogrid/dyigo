//! Port of types2/struct.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn struct_type(&mut self, styp: Ty, e: E) {
        todo!()
    }
    pub fn embedded_field_ident(&mut self, e: E) -> &'static Ident {
        todo!()
    }
    pub fn tag(&mut self, t: E) -> String {
        todo!()
    }
    pub fn ptr_base(&mut self, x: E) -> E {
        todo!()
    }
}
