//! Port of types2/typeparam.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn new_type_param(&mut self, obj: ObjId, constraint: Ty) -> Ty {
        todo!()
    }
    pub fn tparam_obj(&mut self, t: Ty) -> ObjId {
        todo!()
    }
    pub fn tparam_index(&mut self, t: Ty) -> isize {
        todo!()
    }
    pub fn tparam_constraint(&mut self, t: Ty) -> Ty {
        todo!()
    }
    pub fn tparam_set_constraint(&mut self, t: Ty, bound: Ty) {
        todo!()
    }
    pub fn tparam_cleanup(&mut self, t: Ty) {
        todo!()
    }
    pub fn tparam_iface(&mut self, t: Ty) -> Ty {
        todo!()
    }
}
