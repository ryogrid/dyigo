//! Constants of the checker as TIR expressions.

use crate::{Lower, TE};
use dyigo_tir::*;
use dyigo_types2::constant as c;
use dyigo_types2::Const;

impl Lower<'_> {
    /// The constant `v` as a value of basic type `t`.
    pub(crate) fn constant(&mut self, v: &Const, t: Ty) -> TE {
        let types = &self.p.types;
        let kind = match (v, types.basic(t)) {
            (Const::Bool(b), _) => ExprKind::Bool(*b),
            (Const::Str(s), _) => ExprKind::Str(s.to_vec()),
            (_, Some(Basic::Float32)) => ExprKind::Float(c::float32_val(&c::to_float(v)) as f64),
            (_, Some(Basic::Float64)) => ExprKind::Float(c::float64_val(&c::to_float(v))),
            (_, Some(b @ (Basic::Complex64 | Basic::Complex128))) => {
                let z = c::to_complex(v);
                let part = |x: Const| if b == Basic::Complex64 { c::float32_val(&x) as f64 } else { c::float64_val(&x) };
                ExprKind::Complex(part(c::real(&z)), part(c::imag(&z)))
            }
            _ => match c::to_int(v) {
                Const::Int(i) => ExprKind::Int(i),
                x => panic!("constant {x:?} of type {}", types.name(t)),
            },
        };
        TE::new(t, kind)
    }
}
