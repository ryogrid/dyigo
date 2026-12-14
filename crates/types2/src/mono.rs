//! Port of types2/mono.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn monomorph(&mut self) {
        todo!()
    }
    pub fn report_instance_loop(&mut self, v: isize) {
        todo!()
    }
}

#[derive(Default)]
pub struct MonoGraph {}
