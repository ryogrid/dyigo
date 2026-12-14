//! Port of types2/return.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn is_terminating(&mut self, s: &'static Stmt, label: &str) -> bool {
        todo!()
    }
    pub fn is_terminating_list(&mut self, list: &'static [Stmt], label: &str) -> bool {
        todo!()
    }
    pub fn has_break(&mut self, s: &'static Stmt, label: &str, implicit: bool) -> bool {
        todo!()
    }
    pub fn has_break_list(&mut self, list: &'static [Stmt], label: &str, implicit: bool) -> bool {
        todo!()
    }
}
