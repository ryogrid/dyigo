//! Port of types2/under.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {

    /// `t.Underlying()`: never Named, Alias or (except for itself) TypeParam's bound.
    /// The underlying type of a type parameter is its constraint interface. NIL for NIL.
    pub fn underlying(&mut self, t: Ty) -> Ty {
        todo!()
    }
    /// All (type, underlying type) pairs of the type set of `t`; just `t` itself if it is
    /// not a type parameter. (NIL, NIL) stands for "no specific types" (`typeset`, `all`).
    pub fn typeset(&mut self, t: Ty) -> Vec<(Ty, Ty)> {
        todo!()
    }
    /// `underIs`: does `f` hold for all underlying types of the type set?
    pub fn under_is(&mut self, t: Ty, f: &mut dyn FnMut(&mut Checker, Ty) -> bool) -> bool {
        todo!()
    }
    /// `commonUnder`. `cond` returns an error message to stop.
    pub fn common_under(&mut self, t: Ty, cond: &mut dyn FnMut(&mut Checker, Ty, Ty) -> Option<String>) -> Result<Ty, String> {
        todo!()
    }
}
