//! Constant values. Oracle: go/constant.

use num_bigint::BigInt;

#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    Unknown,
    Bool(bool),
    Str(std::rc::Rc<[u8]>),
    Int(BigInt),
    // Float and Complex are added by the owner of this file.
}

impl Const {
    pub fn int(v: i64) -> Const {
        Const::Int(v.into())
    }
}
