//! Port of types2/recording.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn record(&mut self, x: &mut Operand) {
        todo!()
    }
    pub fn record_untyped(&mut self) {
        todo!()
    }
    pub fn record_type_and_value(&mut self, x: E, mode: Mode, typ: Ty, val: &Const) {
        todo!()
    }
    pub fn record_builtin_type(&mut self, f: E, sig: Ty) {
        todo!()
    }
    pub fn record_comma_ok_types(&mut self, x: E, a: &mut Vec<Operand>) {
        todo!()
    }
    pub fn record_instance(&mut self, expr: E, targs: &[Ty], typ: Ty) {
        todo!()
    }
    pub fn record_def(&mut self, id: &'static Ident, obj: ObjId) {
        todo!()
    }
    pub fn record_use(&mut self, id: &'static Ident, obj: ObjId) {
        todo!()
    }
    pub fn record_implicit(&mut self, pos: Pos, obj: ObjId) {
        todo!()
    }
    pub fn record_selection(&mut self, x: E, kind: SelectionKind, recv: Ty, obj: ObjId, index: Vec<usize>, indirect: bool) {
        todo!()
    }
}
