//! Port of types2/subst.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
    pub fn clone_var(&mut self, v: ObjId, typ: Ty) -> ObjId {
        todo!()
    }
    pub fn clone_func(&mut self, f: ObjId, typ: Ty) -> ObjId {
        todo!()
    }
    pub fn replace_recv_type(&mut self, in_: &[ObjId], old: Ty, new: Ty) -> (Vec<ObjId>, bool) {
        todo!()
    }
    pub fn subst(&mut self, pos: Pos, typ: Ty, smap: &SubstMap, expanding: Ty) -> Ty {
        todo!()
    }
}

/// Type parameters to types.
pub type SubstMap = std::collections::HashMap<Ty, Ty>;

pub fn make_subst_map(tpars: &[Ty], targs: &[Ty]) -> SubstMap {
    assert_eq!(tpars.len(), targs.len());
    tpars.iter().copied().zip(targs.iter().copied()).collect()
}
