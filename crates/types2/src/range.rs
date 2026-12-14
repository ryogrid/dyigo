//! Port of types2/range.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn range_stmt(&mut self, inner: u32, range_stmt: &'static Stmt, no_new_var_pos: Pos, s_key: E, s_value: E, s_extra: E, range_var: E, is_def: bool) {
        todo!()
    }
    /// `rangeKeyVal`: (key, value, cause, ok); key and value may be NIL.
    pub fn range_key_val(&mut self, typ: Ty) -> (Ty, Ty, String, bool) {
        todo!()
    }
}
