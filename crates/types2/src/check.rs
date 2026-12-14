//! Port of types2/check.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn lookup_scope(&mut self, name: &str) -> (ScopeId, ObjId) {
        todo!()
    }
    pub fn lookup(&mut self, name: &str) -> ObjId {
        todo!()
    }
    pub fn add_decl_dep(&mut self, to: ObjId) {
        todo!()
    }
    pub fn remember_untyped(&mut self, e: E, lhs: bool, mode: Mode, typ: Ty, val: &Const) {
        todo!()
    }
    pub fn push(&mut self, obj: ObjId) {
        todo!()
    }
    pub fn pop(&mut self) {
        todo!()
    }
    pub fn init_files(&mut self, files: &[&'static File]) {
        todo!()
    }
    pub fn version_max(&mut self, a: GoVersion, b: GoVersion) -> GoVersion {
        todo!()
    }
    pub fn push_pos(&mut self, pos: Pos) {
        todo!()
    }
    pub fn pop_pos(&mut self) {
        todo!()
    }
    pub fn files(&mut self, files: &[&'static File]) -> Result<(), String> {
        todo!()
    }
    pub fn check_files(&mut self, files: &[&'static File]) {
        todo!()
    }
    pub fn process_delayed(&mut self, top: isize) {
        todo!()
    }
    pub fn cleanup(&mut self) {
        todo!()
    }
    pub fn record_type_and_value_in_syntax(&mut self, x: E, mode: Mode, typ: Ty, val: &Const) {
        todo!()
    }
    pub fn record_comma_ok_types_in_syntax(&mut self, x: E, t0: Ty, t1: Ty) {
        todo!()
    }
    pub fn instantiated_ident(&mut self, expr: E) -> &'static Ident {
        todo!()
    }
    /// Checks one package whose imports are already in `pkg_map`. Errors go to `self.errors`.
    pub fn check_package(&mut self, path: &str, files: Vec<&'static File>) -> Checked {
        todo!()
    }
}
