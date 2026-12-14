//! Port of types2/signature.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn new_signature_type(&mut self, recv: ObjId, recv_type_params: &[Ty], type_params: &[Ty], params: Ty, results: Ty, variadic: bool) -> Ty {
        todo!()
    }
    pub fn sig_recv(&mut self, s: Ty) -> ObjId {
        todo!()
    }
    pub fn sig_type_params(&mut self, s: Ty) -> TyList {
        todo!()
    }
    pub fn sig_recv_type_params(&mut self, s: Ty) -> TyList {
        todo!()
    }
    pub fn sig_params(&mut self, s: Ty) -> Ty {
        todo!()
    }
    pub fn sig_results(&mut self, s: Ty) -> Ty {
        todo!()
    }
    pub fn sig_variadic(&mut self, s: Ty) -> bool {
        todo!()
    }
    pub fn func_type(&mut self, sig: Ty, recv_par: &'static Param, tparams: &'static [Param], ftyp: &'static FuncType) {
        todo!()
    }
    pub fn collect_recv(&mut self, rparam: &'static Param, scope_pos: Pos) -> (ObjId, TyList) {
        todo!()
    }
    pub fn unpointer(&mut self, t: Ty) -> Ty {
        todo!()
    }
    pub fn record_parenthesized_recv_types(&mut self, expr: E, typ: Ty) {
        todo!()
    }
    pub fn collect_params(&mut self, kind: VarKind, list: &'static [Param]) -> (&[&'static Ident], Vec<ObjId>, bool) {
        todo!()
    }
    pub fn declare_params(&mut self, names: &[&'static Ident], params: &[ObjId], scope_pos: Pos) {
        todo!()
    }
    pub fn valid_recv(&mut self, pos: Pos, recv: ObjId) {
        todo!()
    }
    pub fn is_c_go_type_obj(&mut self, obj: ObjId) -> bool {
        todo!()
    }
}
