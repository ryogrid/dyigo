//! Port of types2/decl.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn declare(&mut self, scope: ScopeId, id: &'static Ident, obj: ObjId, pos: Pos) {
        todo!()
    }
    pub fn path_string(&mut self, path: &[ObjId]) -> String {
        todo!()
    }
    pub fn obj_decl(&mut self, obj: ObjId) {
        todo!()
    }
    pub fn valid_cycle(&mut self, obj: ObjId) -> bool {
        todo!()
    }
    pub fn cycle_error(&mut self, cycle: &[ObjId], start: isize) {
        todo!()
    }
    pub fn first_in_src(&mut self, path: &[ObjId]) -> isize {
        todo!()
    }
    pub fn const_decl(&mut self, obj: ObjId, typ: E, init: E, inherited: bool) {
        todo!()
    }
    pub fn var_decl(&mut self, obj: ObjId, lhs: &[ObjId], typ: E, init: E) {
        todo!()
    }
    pub fn is_imported_constraint(&mut self, typ: Ty) -> bool {
        todo!()
    }
    pub fn type_decl(&mut self, obj: ObjId, tdecl: &'static TypeSpec) {
        todo!()
    }
    pub fn bound(&mut self, x: E) -> Ty {
        todo!()
    }
    pub fn declare_type_param(&mut self, name: &'static Ident, scope_pos: Pos) -> Ty {
        todo!()
    }
    pub fn collect_methods(&mut self, obj: ObjId) {
        todo!()
    }
    pub fn check_field_uniqueness(&mut self, base: Ty) {
        todo!()
    }
    pub fn func_decl(&mut self, obj: ObjId, decl: ObjId) {
        todo!()
    }
    pub fn collect_type_params(&mut self, list: &'static [dyigo_syntax::ast::TypeParam]) -> TyList {
        todo!()
    }
    pub fn decl_stmt(&mut self, list: &'static [Decl]) {
        todo!()
    }
}
