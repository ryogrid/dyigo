//! Types, constants and the type checker. Oracle: cmd/compile/internal/types2.
//!
//! This is the M1 checker. It covers a subset of Go and reports everything else
//! with an error starting with `unsupported:`. Some invalid programs are still
//! accepted; see TODO.md for the measured number.
//! M2 replaces it by a systematic port of types2 (design/02-frontend.md).

pub mod check;
pub mod constant;
pub mod expr;
pub mod stmt;
pub mod types;

pub use check::{check_package, Info, Obj, ObjId, ObjKind, Selection, SelKind, Mode, TV};
pub use constant::Const;
pub use types::*;
