//! Port of types2/infer.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn infer(&mut self, pos: Pos, tparams: &[Ty], targs: &[Ty], params: Ty, args: &mut Vec<Operand>, reverse: bool, err: &mut ErrorDesc) -> Vec<Ty> {
        todo!()
    }
    pub fn rename_t_params(&mut self, pos: Pos, tparams: &[Ty], typ: Ty) -> (Vec<Ty>, Ty) {
        todo!()
    }
    pub fn type_params_string(&mut self, list: &[Ty]) -> String {
        todo!()
    }
    pub fn is_parameterized(&mut self, tparams: &[Ty], typ: Ty) -> bool {
        todo!()
    }
    pub fn core_term(&mut self, tpar: Ty) -> (Option<Term>, bool) {
        todo!()
    }
    pub fn kill_cycles(&mut self, tparams: &[Ty], inferred: &[Ty]) {
        todo!()
    }
}
