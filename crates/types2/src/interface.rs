//! Port of types2/interface.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn iface_type_set(&mut self, t: Ty) -> Rc<TypeSet> {
        todo!()
    }
    pub fn new_interface_type(&mut self, methods: &[ObjId], embeddeds: &[Ty]) -> Ty {
        todo!()
    }
    pub fn new_interface(&mut self) -> Ty {
        todo!()
    }
    pub fn iface_mark_implicit(&mut self, t: Ty) {
        todo!()
    }
    pub fn iface_num_explicit_methods(&mut self, t: Ty) -> isize {
        todo!()
    }
    pub fn iface_explicit_method(&mut self, t: Ty, i: isize) -> ObjId {
        todo!()
    }
    pub fn iface_num_embeddeds(&mut self, t: Ty) -> isize {
        todo!()
    }
    pub fn iface_embedded_type(&mut self, t: Ty, i: isize) -> Ty {
        todo!()
    }
    pub fn iface_num_methods(&mut self, t: Ty) -> isize {
        todo!()
    }
    pub fn iface_method(&mut self, t: Ty, i: isize) -> ObjId {
        todo!()
    }
    pub fn iface_empty(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn iface_is_comparable(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn iface_is_method_set(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn iface_is_implicit(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn iface_cleanup(&mut self, t: Ty) {
        todo!()
    }
    pub fn interface_type(&mut self, ityp: Ty, iface: E, def: ObjId) {
        todo!()
    }
}
