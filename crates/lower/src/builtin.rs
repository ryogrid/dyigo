//! Predeclared functions and package unsafe.

use crate::{Lower, TE};
use dyigo_syntax::ast::{self, ExprKind as A};
use dyigo_syntax::parser::unparen;
use dyigo_tir::types::ANY;
use dyigo_tir::*;
use dyigo_types2 as t2;
use dyigo_types2::{BuiltinId as B, E};

impl Lower<'_> {
    /// Lowers a call of a builtin; the result is `None` if it has none.
    pub(crate) fn builtin(&mut self, e: E, b: B, args: &'static [ast::Expr], spread: bool) -> Option<TE> {
        let rt = match b {
            B::Append | B::Cap | B::Complex | B::Copy | B::Imag | B::Len | B::Make | B::Max | B::Min | B::New | B::Real
            | B::Recover | B::Add | B::Alignof | B::Offsetof | B::Sizeof | B::Slice | B::SliceData | B::String | B::StringData => {
                Some(self.type_of(e))
            }
            _ => None,
        };
        let uintptr = |v: u64| Some(TE::int(Basic::Uintptr.ty(), v as i64));
        match b {
            B::Append if spread => {
                let slice = self.expr_as(&args[0], rt.unwrap());
                if let A::Call { fun, args: make, .. } = &unparen(&args[1]).kind {
                    // Oracle: extendSlice in cmd/compile/internal/walk/assign.go.
                    if make.len() == 2 && self.builtin_of(fun) == Some(B::Make) {
                        let slice = self.temp(slice);
                        let by = self.size_arg(&make[1]);
                        let dst = self.dst(slice.ty);
                        self.push(Stmt::Extend { dst, slice, by });
                        return Some(self.var(dst));
                    }
                }
                let from = self.expr(&args[1]);
                let from = self.convert_nil(from, rt.unwrap());
                return Some(self.append(slice, vec![], Some(from)));
            }
            B::Make => {
                let t = rt.unwrap();
                let mut sizes = args[1..].iter().map(|a| self.size_arg(a)).collect::<Vec<_>>().into_iter();
                let dst = self.dst(t);
                let s = match self.p.types.ukind(t) {
                    Kind::Slice(_) => {
                        let len = sizes.next().unwrap();
                        let len = self.temp(len);
                        let cap = sizes.next().unwrap_or_else(|| len.clone());
                        Stmt::MakeSlice { dst, len, cap, mem: Storage::Heap }
                    }
                    Kind::Map(..) => Stmt::MakeMap { dst, hint: sizes.next(), mem: Storage::Heap },
                    Kind::Chan(..) => Stmt::MakeChan { dst, size: sizes.next() },
                    k => unreachable!("make of {k:?}"),
                };
                self.push(s);
                return Some(self.var(dst));
            }
            B::New => {
                let t = rt.unwrap();
                let et = self.p.types.elem(t);
                let v = if self.is_type(&args[0]) { TE::zero(et) } else { self.expr_as(&args[0], et) };
                return Some(TE::new(t, ExprKind::New(Box::new(v))));
            }
            // Constant unless they depend on type parameters.
            B::Sizeof => {
                let t = self.type_of(&args[0]);
                return uintptr(self.p.types.size_align(t).0);
            }
            B::Alignof => {
                let t = self.type_of(&args[0]);
                return uintptr(self.p.types.size_align(t).1);
            }
            B::Offsetof => {
                let x = unparen(&args[0]);
                let A::Selector(base, _) = &x.kind else { unreachable!() };
                let sel = self.c.info.selections[&x.id].clone();
                let mut t = self.type_of(base);
                t = self.p.types.elem_of_ptr(t).unwrap_or(t);
                let mut off = 0;
                for i in &sel.index {
                    off += self.p.types.struct_layout(t).0[*i];
                    let Kind::Struct(f) = self.p.types.ukind(t) else { unreachable!() };
                    t = f[*i].ty;
                }
                return uintptr(off);
            }
            _ => {}
        }
        let tuple = args.len() == 1 && matches!(self.c.ty(self.tv(&args[0]).typ), t2::Type::Tuple(_));
        let vals = match b {
            // append(f()) and complex(f())
            B::Append | B::Complex if tuple => {
                let v = self.call(unparen(&args[0]));
                let Some(t) = rt else { unreachable!() };
                if b == B::Append {
                    let et = self.p.types.elem(t);
                    v.into_iter().enumerate().map(|(i, x)| self.convert(x, if i == 0 { t } else { et })).collect()
                } else {
                    v
                }
            }
            B::Max | B::Min => args.iter().map(|a| self.expr_as(a, rt.unwrap())).collect(),
            B::Complex => {
                let part = if self.p.types.basic(rt.unwrap()) == Some(Basic::Complex64) { Basic::Float32 } else { Basic::Float64 };
                args.iter().map(|a| self.expr_as(a, part.ty())).collect()
            }
            B::Append => {
                let t = rt.unwrap();
                let et = self.p.types.elem(t);
                args.iter().enumerate().map(|(i, a)| self.expr_as(a, if i == 0 { t } else { et })).collect()
            }
            _ => self.builtin_args(b, args),
        };
        self.builtin_apply(b, vals, rt)
    }

    pub(crate) fn convert_nil(&mut self, v: TE, t: Ty) -> TE {
        if v.ty == types::INVALID { TE::zero(t) } else { v }
    }

    fn size_arg(&mut self, a: E) -> TE {
        match self.tv(a).val.clone() {
            // May be written as a float constant.
            Some(v) => self.constant(&v, Basic::Int.ty()),
            None => self.expr(a),
        }
    }

    /// Operands of a builtin that may be called by go and defer, or whose
    /// operands have no other context.
    pub(crate) fn builtin_args(&mut self, b: B, args: &'static [ast::Expr]) -> Vec<TE> {
        if let [a] = args {
            if matches!(self.c.ty(self.tv(a).typ), t2::Type::Tuple(_)) {
                return self.call(unparen(a)); // print(f())
            }
        }
        let mut vals: Vec<TE> = vec![];
        for (i, a) in args.iter().enumerate() {
            let v = match b {
                B::Panic => self.expr_as(a, ANY),
                B::Delete if i == 1 => {
                    let Kind::Map(k, _) = *self.p.types.ukind(vals[0].ty) else { unreachable!() };
                    self.expr_as(a, k)
                }
                _ => self.expr(a),
            };
            vals.push(v);
        }
        vals
    }

    fn append(&mut self, slice: TE, elems: Vec<TE>, spread: Option<TE>) -> TE {
        let dst = self.dst(slice.ty);
        self.push(Stmt::Append { dst, slice, elems, spread, mem: Storage::Heap });
        self.var(dst)
    }

    /// Applies a builtin to evaluated operands. `rt` is the result type, if the
    /// result is wanted.
    pub(crate) fn builtin_apply(&mut self, b: B, mut v: Vec<TE>, rt: Option<Ty>) -> Option<TE> {
        let boxed = |e: TE| Box::new(e);
        let kind = match b {
            B::Append => {
                let s = v.remove(0);
                return Some(self.append(s, v, None));
            }
            B::Len | B::Cap => {
                let x = v.pop().unwrap();
                let t = self.p.types.elem_of_ptr(x.ty).unwrap_or(x.ty);
                if let Kind::Array(n, _) = *self.p.types.ukind(t) {
                    self.push(Stmt::Assign(None, x));
                    return Some(TE::int(rt.unwrap(), n));
                }
                if b == B::Len { ExprKind::Len(boxed(x)) } else { ExprKind::Cap(boxed(x)) }
            }
            B::Complex => {
                let im = v.pop().unwrap();
                ExprKind::MakeComplex(boxed(v.pop().unwrap()), boxed(im))
            }
            B::Real => ExprKind::Real(boxed(v.pop().unwrap())),
            B::Imag => ExprKind::Imag(boxed(v.pop().unwrap())),
            B::Max | B::Min => {
                if v.len() == 1 {
                    return v.pop();
                }
                ExprKind::MinMax { max: b == B::Max, args: v }
            }
            B::Copy => {
                let from = v.pop().unwrap();
                let to = v.pop().unwrap();
                let dst = rt.map(|t| self.dst(t));
                self.push(Stmt::Copy { dst, to, from });
                return dst.map(|d| self.var(d));
            }
            B::Recover => {
                let token = Some(self.token());
                self.var(token.unwrap()); // captures it in thunks and loop bodies
                let dst = rt.map(|t| self.dst(t));
                self.push(Stmt::Recover { dst, token });
                return dst.map(|d| self.var(d));
            }
            B::Add => {
                let n = v.pop().unwrap();
                ExprKind::PtrAdd(boxed(v.pop().unwrap()), boxed(n))
            }
            B::Slice | B::String => {
                let n = v.pop().unwrap();
                let p = boxed(v.pop().unwrap());
                if b == B::Slice { ExprKind::UnsafeSlice(p, boxed(n)) } else { ExprKind::UnsafeString(p, boxed(n)) }
            }
            B::SliceData | B::StringData => ExprKind::DataPtr(boxed(v.pop().unwrap())),
            B::Clear => {
                self.push(Stmt::Clear(v.pop().unwrap()));
                return None;
            }
            B::Close => {
                self.push(Stmt::Close(v.pop().unwrap()));
                return None;
            }
            B::Delete => {
                let key = v.pop().unwrap();
                self.push(Stmt::MapDelete { map: v.pop().unwrap(), key });
                return None;
            }
            B::Panic => {
                self.push(Stmt::Panic(v.pop().unwrap()));
                return None;
            }
            B::Print | B::Println => {
                self.push(Stmt::Print { args: v, newline: b == B::Println });
                return None;
            }
            b => unreachable!("builtin {b:?}"),
        };
        // Builtins are evaluated in order with other calls.
        Some(self.temp(TE::new(rt.unwrap(), kind)))
    }
}
