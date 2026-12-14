//! Port of types2/instantiate.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn instantiate(&mut self, orig: Ty, targs: &[Ty], validate: bool) -> (Ty, Result<(), String>) {
        todo!()
    }
    pub fn validate_t_arg_len(&mut self, pos: Pos, name: &str, want: isize, got: isize) -> bool {
        todo!()
    }
    pub fn verify(&mut self, pos: Pos, tparams: &[Ty], targs: &[Ty]) -> (isize, Result<(), String>) {
        todo!()
    }
    pub fn implements(&mut self, v: Ty, t: Ty, constraint: bool, cause: &mut String) -> bool {
        todo!()
    }
    pub fn mentions(&mut self, t: Ty, typ: Ty) -> bool {
        todo!()
    }
    /// Instantiates a generic Named, Alias or Signature without verifying constraints.
    /// `expanding` is the instance being expanded, or NIL.
    pub fn instance(&mut self, pos: Pos, orig: Ty, targs: &[Ty], expanding: Ty) -> Ty {
        todo!()
    }
}
