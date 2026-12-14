//! Port of types2/lookup.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn lookup_field_or_method_impl(&mut self, t: Ty, addressable: bool, pkg: PkgId, name: &str, fold_case: bool) -> (ObjId, Vec<usize>, bool) {
        todo!()
    }
    pub fn is_interface_ptr(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn interface_ptr_error(&mut self, t: Ty) -> String {
        todo!()
    }
    pub fn func_string(&mut self, f: ObjId, pkg_info: bool) -> String {
        todo!()
    }
    pub fn assertable_to(&mut self, v: Ty, t: Ty, cause: &mut String) -> bool {
        todo!()
    }
    pub fn new_assertable_to(&mut self, v: Ty, t: Ty, cause: &mut String) -> bool {
        todo!()
    }
    pub fn deref(&mut self, typ: Ty) -> (Ty, bool) {
        todo!()
    }
    pub fn deref_struct_ptr(&mut self, typ: Ty) -> Ty {
        todo!()
    }
    pub fn method_index(&mut self, methods: &[ObjId], pkg: PkgId, name: &str, fold_case: bool) -> (isize, ObjId) {
        todo!()
    }
    pub fn field_path(&mut self, typ: Ty, index: &[usize]) -> String {
        todo!()
    }
    /// Returns (object, index path, indirect); the object is NIL if not found, see lookup.go.
    pub fn lookup_field_or_method(&mut self, t: Ty, addressable: bool, pkg: PkgId, name: &str, fold_case: bool) -> (ObjId, Vec<usize>, bool) {
        todo!()
    }
    /// Returns the missing method (or NIL) and whether it exists with a wrong type.
    pub fn missing_method(
        &mut self, v: Ty, t: Ty, static_: bool, equivalent: &mut dyn FnMut(&mut Checker, Ty, Ty) -> bool, cause: &mut String,
    ) -> (ObjId, bool) {
        todo!()
    }
    pub fn has_all_methods(
        &mut self, v: Ty, t: Ty, static_: bool, equivalent: &mut dyn FnMut(&mut Checker, Ty, Ty) -> bool, cause: &mut String,
    ) -> bool {
        todo!()
    }
}
