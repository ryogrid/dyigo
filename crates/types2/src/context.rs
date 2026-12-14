//! Port of types2/context.go.
#![allow(unused_variables, unused_imports)]

use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use std::rc::Rc;

impl Checker {
}

/// Finds identical instances by hash.
#[derive(Default)]
pub struct Context {
    // Interior mutability, because hashing happens under shared borrows.
    ids: std::cell::RefCell<std::collections::HashMap<Ty, usize>>,
    /// Instances by hash: origin, type arguments, instance.
    pub map: std::collections::HashMap<String, Vec<(Ty, TyList, Ty)>>,
}

impl Context {
    /// A unique number for an origin type (`getID`).
    pub fn get_id(&self, t: Ty) -> usize {
        let mut ids = self.ids.borrow_mut();
        let n = ids.len();
        *ids.entry(t).or_insert(n)
    }
}
