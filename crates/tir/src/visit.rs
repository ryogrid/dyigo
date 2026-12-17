//! Walking over statements and expressions.

use crate::*;

macro_rules! walkers {
    ($children:ident, $exprs:ident, $blocks:ident, $iter:ident, $($m:tt)?) => {
        impl Expr {
            /// Calls `f` for the direct operands.
            pub fn $children(&$($m)? self, f: &mut dyn FnMut(&$($m)? Expr)) {
                use ExprKind::*;
                match &$($m)? self.kind {
                    Zero | Bool(_) | Int(_) | Float(_) | Complex(..) | Str(_) | Var(_) | Global(_) | Func(_) | Closure(_) | Buffer(_) => {}
                    Deref(x) | Field(x, _) | Addr(x) | CodePtr(x) | Unary(_, x) | IsNil(x) | Convert(x) | ToIface(x) | TypeIs(x, _)
                    | Unpack(x) | Len(x) | Cap(x) | Real(x) | Imag(x) | New(x) | DataPtr(x) => f(x),
                    Index(x, y) | Binary(_, x, y) | Compare(_, x, y) | AndAnd(x, y) | OrOr(x, y) | MakeComplex(x, y) | PtrAdd(x, y)
                    | UnsafeSlice(x, y) | UnsafeString(x, y) => {
                        f(x);
                        f(y);
                    }
                    Concat(v) | MinMax { args: v, .. } => v.$iter().for_each(f),
                    Slice(x, v) => {
                        f(x);
                        v.$iter().flatten().for_each(|x| f(x));
                    }
                    Aggregate(v) | SliceLit(_, v) => v.$iter().for_each(|x| f(&$($m)? x.1)),
                }
            }
        }
        impl Stmt {
            /// The expressions of the statement itself, without those of statements in it.
            pub fn $exprs(&$($m)? self, f: &mut dyn FnMut(&$($m)? Expr)) {
                match self {
                    Stmt::At(_) | Stmt::Loop { .. } | Stmt::Block { .. } | Stmt::Inlined { .. } | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Label(_)
                    | Stmt::Goto(_) | Stmt::Return | Stmt::Recover { .. } | Stmt::MapIterNext { .. } => {}
                    Stmt::Declare(_, e) | Stmt::If(e, ..) | Stmt::Go(e) | Stmt::Panic(e) | Stmt::Close(e) | Stmt::Clear(e)
                    | Stmt::PanicRangeState(e) => f(e),
                    Stmt::Defer { closure, .. } => f(closure),
                    Stmt::Assign(place, e) => {
                        place.$iter().for_each(&mut *f);
                        f(e);
                    }
                    Stmt::Call { callee, args, .. } => {
                        args.$iter().for_each(&mut *f);
                        if let Callee::Value(e) | Callee::Known(_, e) | Callee::Method(e, _) = callee {
                            f(e);
                        }
                    }
                    Stmt::DeferCallee(callee) | Stmt::Forward { callee, .. } => {
                        if let Callee::Value(e) | Callee::Known(_, e) | Callee::Method(e, _) = callee {
                            f(e);
                        }
                    }
                    Stmt::Print { args, .. } | Stmt::KeepAlive(args) => args.$iter().for_each(f),
                    Stmt::Send(a, b) => {
                        f(a);
                        f(b);
                    }
                    Stmt::Recv { chan, .. } => f(chan),
                    Stmt::Select { cases, .. } => {
                        for c in cases {
                            f(&$($m)? c.chan);
                            c.send.$iter().for_each(&mut *f);
                        }
                    }
                    Stmt::TypeAssert { x, .. } => f(x),
                    Stmt::MakeSlice { len, cap, .. } => {
                        f(len);
                        f(cap);
                    }
                    Stmt::MakeMap { hint, .. } => hint.$iter().for_each(f),
                    Stmt::MakeChan { size, .. } => size.$iter().for_each(f),
                    Stmt::MapGet { map, key, .. } | Stmt::MapSlot { map, key, .. } | Stmt::MapDelete { map, key } => {
                        f(map);
                        f(key);
                    }
                    Stmt::MapSet { map, key, value } => {
                        f(map);
                        f(key);
                        f(value);
                    }
                    Stmt::Append { slice, elems, spread, .. } => {
                        f(slice);
                        elems.$iter().for_each(&mut *f);
                        spread.$iter().for_each(f);
                    }
                    Stmt::Extend { slice, by, .. } => {
                        f(slice);
                        f(by);
                    }
                    Stmt::Copy { to, from, .. } => {
                        f(to);
                        f(from);
                    }
                    Stmt::MapIterInit { map, .. } => f(map),
                    Stmt::DecodeRune { s, pos, .. } => {
                        f(s);
                        f(pos);
                    }
                }
            }
            /// The lists of statements in the statement.
            pub fn $blocks(&$($m)? self, f: &mut dyn FnMut(&$($m)? Vec<Stmt>)) {
                match self {
                    Stmt::If(_, a, b) | Stmt::Loop { body: a, post: b, .. } => {
                        f(a);
                        f(b);
                    }
                    Stmt::Block { body, .. } | Stmt::Inlined { body, .. } => f(body),
                    _ => {}
                }
            }
        }
    };
}
walkers!(children, exprs, blocks, iter,);
walkers!(children_mut, exprs_mut, blocks_mut, iter_mut, mut);

/// Calls `f` for all statements, outer ones first.
pub fn walk(list: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for s in list {
        f(s);
        s.blocks(&mut |b| walk(b, f));
    }
}
pub fn walk_mut(list: &mut [Stmt], f: &mut dyn FnMut(&mut Stmt)) {
    for s in list {
        f(s);
        s.blocks_mut(&mut |b| walk_mut(b, f));
    }
}

impl Stmt {
    /// The variables that the statement itself sets, other than by Declare and Assign.
    pub fn dsts(&self, f: &mut dyn FnMut(VarId)) {
        match self {
            Stmt::Call { dsts, .. } => dsts.iter().flatten().for_each(|v| f(*v)),
            Stmt::Recv { dst, ok, .. } | Stmt::TypeAssert { dst, ok, .. } | Stmt::MapGet { dst, ok, .. } => dst.iter().chain(ok).for_each(|v| f(*v)),
            Stmt::Recover { dst, .. } | Stmt::Copy { dst, .. } => dst.iter().for_each(|v| f(*v)),
            Stmt::Select { cases, chosen, ok, .. } => {
                cases.iter().filter_map(|c| c.dst).for_each(&mut *f);
                f(*chosen);
                f(*ok);
            }
            Stmt::MakeSlice { dst, .. } | Stmt::MakeMap { dst, .. } | Stmt::MakeChan { dst, .. } | Stmt::Append { dst, .. } | Stmt::MapSlot { dst, .. } | Stmt::Extend { dst, .. } => f(*dst),
            Stmt::MapIterInit { it, .. } => f(*it),
            Stmt::MapIterNext { more, key, value, .. } => {
                f(*more);
                key.iter().chain(value).for_each(|v| f(*v));
            }
            Stmt::DecodeRune { rune, width, .. } => {
                f(*rune);
                f(*width);
            }
            _ => {}
        }
    }
    /// All variables of the statement itself that are not in expressions.
    pub fn vars_mut(&mut self, f: &mut dyn FnMut(&mut VarId)) {
        match self {
            Stmt::Declare(v, _) | Stmt::Defer { frame: v, .. } => f(v),
            Stmt::Call { dsts, .. } => dsts.iter_mut().flatten().for_each(f),
            Stmt::Recv { dst, ok, .. } | Stmt::TypeAssert { dst, ok, .. } | Stmt::MapGet { dst, ok, .. } => dst.iter_mut().chain(ok).for_each(f),
            Stmt::Recover { dst, token } => dst.iter_mut().chain(token).for_each(f),
            Stmt::Copy { dst, .. } => dst.iter_mut().for_each(f),
            Stmt::Select { cases, chosen, ok, .. } => {
                cases.iter_mut().filter_map(|c| c.dst.as_mut()).for_each(&mut *f);
                f(chosen);
                f(ok);
            }
            Stmt::MakeSlice { dst, .. } | Stmt::MakeMap { dst, .. } | Stmt::MakeChan { dst, .. } | Stmt::Append { dst, .. } | Stmt::MapSlot { dst, .. } | Stmt::Extend { dst, .. } => f(dst),
            Stmt::MapIterInit { it, .. } => f(it),
            Stmt::MapIterNext { it, more, key, value } => {
                f(it);
                f(more);
                key.iter_mut().chain(value).for_each(f);
            }
            Stmt::DecodeRune { rune, width, .. } => {
                f(rune);
                f(width);
            }
            _ => {}
        }
    }
    /// The label that the statement itself declares or refers to.
    pub fn label_mut(&mut self) -> Option<&mut LabelId> {
        match self {
            Stmt::Loop { label, .. } | Stmt::Block { label, .. } => Some(label),
            Stmt::Break(l) | Stmt::Continue(l) | Stmt::Label(l) | Stmt::Goto(l) => Some(l),
            _ => None,
        }
    }
    /// Where the memory comes from that the statement itself allocates.
    pub fn mem_mut(&mut self) -> Option<&mut Storage> {
        match self {
            Stmt::Defer { mem, .. } | Stmt::MakeSlice { mem, .. } | Stmt::MakeMap { mem, .. } | Stmt::Append { mem, .. } => Some(mem),
            _ => None,
        }
    }
}
