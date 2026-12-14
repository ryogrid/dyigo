//! Port of types2/builtins.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn builtin(&mut self, x: &mut Operand, call: E, id: BuiltinId) -> bool {
        todo!()
    }
    pub fn slice_elem(&mut self, x: &mut Operand) -> (Ty, Option<String>) {
        todo!()
    }
    pub fn has_var_size(&mut self, t: Ty) -> bool {
        todo!()
    }
    pub fn make_sig(&mut self, res: Ty, args: &[Ty]) -> Ty {
        todo!()
    }
    pub fn array_ptr_deref(&mut self, typ: Ty) -> Ty {
        todo!()
    }
}
