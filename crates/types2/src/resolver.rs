//! Port of types2/resolver.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn arity(&mut self, pos: Pos, names: &[&'static Ident], inits: &[E], const_decl: bool, inherited: bool) {
        todo!()
    }
    pub fn validated_import_path(&mut self, path: &str) -> (String, Result<(), String>) {
        todo!()
    }
    pub fn declare_pkg_obj(&mut self, ident: &'static Ident, obj: ObjId, d: ObjId) {
        todo!()
    }
    pub fn filename(&mut self, file_no: isize) -> String {
        todo!()
    }
    pub fn import_package(&mut self, pos: Pos, path: &str, dir: &str) -> PkgId {
        todo!()
    }
    pub fn collect_objects(&mut self) {
        todo!()
    }
    pub fn sort_objects(&mut self) {
        todo!()
    }
    pub fn unpack_recv(&mut self, rtyp: E, unpack_params: bool) -> (bool, E, &[&'static Ident]) {
        todo!()
    }
    pub fn resolve_base_type_name(&mut self, ptr: bool, name: &'static Ident) -> (bool, ObjId) {
        todo!()
    }
    pub fn package_objects(&mut self) {
        todo!()
    }
    pub fn unused_imports(&mut self) {
        todo!()
    }
    pub fn error_unused_pkg(&mut self, obj: ObjId) {
        todo!()
    }
    pub fn dir(&mut self, path: &str) -> String {
        todo!()
    }
}
