//! Port of types2/initorder.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn init_order(&mut self) {
        todo!()
    }
    pub fn report_cycle(&mut self, cycle: &[ObjId]) {
        todo!()
    }
}
