//! Static initialisation: package variables whose initial value is known at
//! compile time. Oracle: cmd/compile/internal/staticinit.

use crate::{Lower, TE};
use dyigo_tir::*;

fn is_static(e: &TE) -> bool {
    match &e.kind {
        ExprKind::New(x) | ExprKind::ToIface(x) => is_static(x),
        ExprKind::Aggregate(v) | ExprKind::SliceLit(_, v) => v.iter().all(|x| is_static(&x.1)),
        ExprKind::Addr(x) => matches!(x.kind, ExprKind::Global(_)),
        _ => e.is_const(),
    }
}

impl Lower<'_> {
    /// The value as static data, creating globals for objects it points to.
    pub(crate) fn static_data(&mut self, e: &TE) -> Option<Data> {
        is_static(e).then(|| self.data(e))
    }
    fn hidden(&mut self, ty: Ty, init: Data) -> GlobalId {
        self.statics += 1;
        let name = format!("{}.stmp_{}", self.package, self.statics);
        self.new_global(name, ty, init)
    }
    fn data(&mut self, e: &TE) -> Data {
        match &e.kind {
            ExprKind::Zero => Data::Zero,
            ExprKind::Bool(b) => Data::Int((*b as i64).into()),
            ExprKind::Int(i) => Data::Int(i.clone()),
            ExprKind::Float(f) => Data::Float(*f),
            ExprKind::Complex(r, i) => Data::Complex(*r, *i),
            ExprKind::Str(s) => Data::Str(s.clone()),
            ExprKind::Func(f) => Data::Func(*f),
            ExprKind::Addr(x) => match x.kind {
                ExprKind::Global(g) => Data::Addr(g),
                _ => unreachable!(),
            },
            ExprKind::New(x) => {
                let d = self.data(x);
                Data::Addr(self.hidden(x.ty, d))
            }
            ExprKind::Aggregate(v) => Data::Aggregate(v.iter().map(|(i, x)| (*i, self.data(x))).collect()),
            ExprKind::SliceLit(n, v) => {
                let et = self.p.types.elem(e.ty);
                let at = self.p.types.mk(Kind::Array(*n, et));
                let d = Data::Aggregate(v.iter().map(|(i, x)| (*i, self.data(x))).collect());
                Data::Slice(self.hidden(at, d), *n)
            }
            ExprKind::ToIface(x) => {
                let d = self.data(x);
                if self.p.types.is_direct(x.ty) {
                    return Data::Iface(x.ty, Box::new(d));
                }
                Data::Iface(x.ty, Box::new(Data::Addr(self.hidden(x.ty, d))))
            }
            k => unreachable!("static {k:?}"),
        }
    }
}
