//! Port of types2/stmt.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn func_body(&mut self, decl: ObjId, name: &str, sig: Ty, body: &'static Block, iota: &Const) {
        todo!()
    }
    pub fn usage(&mut self, scope: ScopeId) {
        todo!()
    }
    pub fn simple_stmt(&mut self, s: &'static Stmt) {
        todo!()
    }
    pub fn trim_trailing_empty_stmts(&mut self, list: &'static [Stmt]) -> &'static [Stmt] {
        todo!()
    }
    pub fn stmt_list(&mut self, ctxt: u32, list: &'static [Stmt]) {
        todo!()
    }
    pub fn close_scope(&mut self) {
        todo!()
    }
    pub fn suspended_call(&mut self, keyword: &str, call: E) {
        todo!()
    }
    pub fn is_nil(&mut self, e: E) -> bool {
        todo!()
    }
    pub fn stmt(&mut self, ctxt: u32, s: &'static Stmt) {
        todo!()
    }
    pub fn switch_stmt(&mut self, inner: u32, s: &'static Stmt) {
        todo!()
    }
}
