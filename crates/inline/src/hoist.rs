//! Fields and globals read in loops, out of them (design/llvm-hints/07-slice-headers-out-of-loops.md).
//!
//! ```text
//!     for k := range a { b[k] = p.w[k*step] * a[k] }
//! ```
//!
//! becomes
//!
//! ```text
//!     if p != nil && b's elements are not where p.w is { h := p.w; the loop with h for p.w } else { the loop }
//! ```
//!
//! LLVM knows nothing of Go's types, so a store of a float64 to `b[k]` might change `p.w` for all it knows: it loads the header
//! of `p.w` again in each round, and does not use vectors for the loop. In the first version nothing can change `p.w`: the loop
//! calls nothing and writes only its own variables and elements of slices that are not where the values read are. The same for
//! fields of other types (`i < p.n`) and for globals.

use dyigo_tir::hash::{HashMap, HashSet};
use dyigo_tir::*;

/// The most nodes of a loop that gets a second version, as in bounds.rs.
const MAX_NODES: i32 = 150;
/// The most values read and slices written of a loop: the condition compares each slice with each pointer or global.
const MAX_READ: usize = 6;
const MAX_WRITTEN: usize = 6;

/// Returns the labels of the loops kept as they were, which bounds.rs leaves alone: they run only if something overlaps.
pub(crate) fn hoist_headers(p: &mut Program, next: &mut LabelId) -> HashSet<(FuncId, LabelId)> {
    let mut funcs = std::mem::take(&mut p.funcs);
    let mut slow = HashSet::default();
    for (id, f) in funcs.iter_mut().enumerate().filter(|(_, f)| !super::in_runtime(&f.package)) {
        let mut h = Hoister { p, next: *next, func: id as FuncId, slow: &mut slow };
        h.list(&mut f.body);
        *next = h.next;
    }
    p.funcs = funcs;
    if std::env::var_os("DYIGO_HOIST_STATS").is_some() {
        eprintln!("hoist: {} loops with fields or globals out of them", slow.len());
    }
    slow
}

struct Hoister<'a> {
    p: &'a mut Program,
    next: LabelId,
    func: FuncId,
    slow: &'a mut HashSet<(FuncId, LabelId)>,
}

/// What is read: a field through a pointer variable, or a global.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Src {
    Field(VarId, usize),
    Global(GlobalId),
}

fn source(e: &Expr) -> Option<Src> {
    match &e.kind {
        ExprKind::Global(g) => Some(Src::Global(*g)),
        ExprKind::Field(x, f) => match &x.kind {
            ExprKind::Deref(q) => match q.kind {
                ExprKind::Var(v) => Some(Src::Field(v, *f)),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

impl Hoister<'_> {
    fn list(&mut self, list: &mut [Stmt]) {
        for s in list {
            if matches!(s, Stmt::Loop { .. }) {
                if let Some(new) = self.version(s) {
                    *s = new;
                    continue;
                }
            }
            s.blocks_mut(&mut |b| self.list(b));
        }
    }

    /// A variable that only the function itself changes, by its name.
    fn local(&self, v: VarId) -> bool {
        let x = &self.p.vars[v as usize];
        !x.addr_taken && !(x.captured && x.changed)
    }
    fn is_slice(&self, t: Ty) -> bool {
        matches!(self.p.types.ukind(t), Kind::Slice(_))
    }
    /// Values worth reading once: slices, pointers and scalars.
    fn worth(&self, t: Ty) -> bool {
        match self.p.types.ukind(t) {
            Kind::Slice(_) | Kind::Pointer(_) => true,
            Kind::Basic(b) => !matches!(b, Basic::Complex64 | Basic::Complex128),
            _ => false,
        }
    }
    /// The variable whose own memory a place is part of: through fields and elements of arrays, not through slices or pointers.
    fn own_root(&self, e: &Expr) -> Option<VarId> {
        match &e.kind {
            ExprKind::Var(v) => Some(*v),
            ExprKind::Field(x, _) => self.own_root(x),
            ExprKind::Index(x, _) if matches!(self.p.types.ukind(x.ty), Kind::Array(..)) => self.own_root(x),
            _ => None,
        }
    }

    /// The two versions of a loop, if it reads fields or globals that can be read once.
    fn version(&mut self, s: &Stmt) -> Option<Stmt> {
        let Stmt::Loop { label, body, post } = s else { return None };
        // Loops of the form `for cond {}` may wait for another goroutine, and keep reading memory (R4, design/o4/07).
        if post.is_empty() {
            return None;
        }
        // Small, innermost, without calls; the variables it changes.
        let mut changed = HashSet::default();
        let mut nodes = 0;
        let mut ok = true;
        for list in [body, post] {
            walk(list, &mut |s| {
                ok &= matches!(s, Stmt::At(_) | Stmt::Declare(..) | Stmt::Assign(..) | Stmt::If(..) | Stmt::Block { .. } | Stmt::Inlined { .. } | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return);
                match s {
                    Stmt::Declare(v, _) => {
                        changed.insert(*v);
                    }
                    Stmt::Assign(Some(x), _) => changed.extend(self.own_root(x)),
                    _ => {}
                }
                s.exprs(&mut |e| ok &= plain(e, &mut nodes));
            });
        }
        if !ok || nodes > MAX_NODES {
            return None;
        }
        // What the loop reads through pointers that it does not change, and from globals.
        let mut read: Vec<(Src, Ty)> = vec![];
        for list in [body, post] {
            walk(list, &mut |s| {
                s.exprs(&mut |e| self.reads(e, &changed, &mut read));
            });
        }
        // Only loops that work on slices: one that reads only scalars may be watching a variable that another goroutine sets, as
        // tests/diff/busywait.go's readCounter does, and gc reads it again in each round.
        if read.is_empty() || read.len() > MAX_READ || !read.iter().any(|r| self.is_slice(r.1)) {
            return None;
        }
        // Variables declared in the loop as copies of slices that it does not change or reads once, as range loops and assignments
        // like `p.s[i] *= k` do: what they are copies of.
        let mut copies: HashMap<VarId, Expr> = HashMap::default();
        for list in [body, post] {
            walk(list, &mut |s| {
                let Stmt::Declare(v, e) = s else { return };
                if !self.is_slice(self.p.vars[*v as usize].ty) || self.p.vars[*v as usize].reassigned || !self.local(*v) {
                    return;
                }
                match &e.kind {
                    ExprKind::Var(u) if self.local(*u) && !changed.contains(u) => {
                        copies.insert(*v, e.clone());
                    }
                    _ if source(e).is_some_and(|src| read.iter().any(|r| r.0 == src)) => {
                        copies.insert(*v, e.clone());
                    }
                    _ => {}
                }
            });
        }
        // Where the loop stores: its own variables, or elements of slices that are local variables it does not change, or that it
        // reads once.
        let mut written: Vec<Expr> = vec![];
        for list in [body, post] {
            walk(list, &mut |s| {
                if let Stmt::Assign(Some(x), _) = s {
                    ok &= self.store(x, &changed, &copies, &read, &mut written);
                }
            });
        }
        if !ok || written.len() > MAX_WRITTEN {
            return None;
        }

        // The condition.
        let (b, uptr, int) = (Basic::Bool.ty(), Basic::Uintptr.ty(), Basic::Int.ty());
        let unsafe_ptr = Basic::UnsafePointer.ty();
        let and = |a: Expr, c: Expr| Expr::new(b, ExprKind::AndAnd(Box::new(a), Box::new(c)));
        let address = |e: Expr| {
            let e = if e.ty == unsafe_ptr { e } else { Expr::new(unsafe_ptr, ExprKind::Convert(Box::new(e))) };
            Expr::new(uptr, ExprKind::Convert(Box::new(e)))
        };
        let plus = |e: Expr, n: u64| if n == 0 { e } else { Expr::new(uptr, ExprKind::Binary(BinOp::Add, Box::new(e), Box::new(Expr::int(uptr, n as i64)))) };
        // The memory that is read, by pointer or global: from the first byte of the first field read to past the last.
        let mut ranges: Vec<(Expr, u64, u64)> = vec![];
        let mut pointers: Vec<VarId> = vec![];
        for (src, t) in &read {
            let size = self.p.types.size_align(*t).0;
            match *src {
                Src::Field(v, f) => {
                    let pt = self.p.vars[v as usize].ty;
                    let Kind::Pointer(st) = *self.p.types.ukind(pt) else { unreachable!() };
                    let off = self.p.types.struct_layout(st).0[f];
                    match ranges.iter_mut().find(|r| matches!(r.0.kind, ExprKind::Var(u) if u == v)) {
                        Some(r) => (r.1, r.2) = (r.1.min(off), r.2.max(off + size)),
                        None => ranges.push((Expr::new(pt, ExprKind::Var(v)), off, off + size)),
                    }
                    if !pointers.contains(&v) {
                        pointers.push(v);
                    }
                }
                Src::Global(g) => {
                    let gt = self.p.globals[g as usize].ty;
                    let pt = self.p.types.mk(Kind::Pointer(gt));
                    ranges.push((Expr::new(pt, ExprKind::Addr(Box::new(Expr::new(gt, ExprKind::Global(g))))), 0, size));
                }
            }
        }
        let mut cond: Option<Expr> = None;
        let mut add = |c: Expr| cond = Some(match cond.take() { Some(x) => and(x, c), None => c });
        for v in &pointers {
            let x = Expr::new(self.p.vars[*v as usize].ty, ExprKind::Var(*v));
            add(Expr::new(b, ExprKind::Unary(UnOp::Not, Box::new(Expr::new(b, ExprKind::IsNil(Box::new(x)))))));
        }
        for w in &written {
            let Kind::Slice(el) = *self.p.types.ukind(w.ty) else { unreachable!() };
            let size = self.p.types.size_align(el).0 as i64;
            let start = address(Expr::new(unsafe_ptr, ExprKind::DataPtr(Box::new(w.clone()))));
            let len = Expr::new(uptr, ExprKind::Convert(Box::new(Expr::new(int, ExprKind::Len(Box::new(w.clone()))))));
            let bytes = Expr::new(uptr, ExprKind::Binary(BinOp::Mul, Box::new(len), Box::new(Expr::int(uptr, size))));
            let end = Expr::new(uptr, ExprKind::Binary(BinOp::Add, Box::new(start.clone()), Box::new(bytes)));
            for (base, lo, hi) in &ranges {
                let a = address(base.clone());
                let before = Expr::new(b, ExprKind::Compare(CmpOp::Le, Box::new(end.clone()), Box::new(plus(a.clone(), *lo))));
                let after = Expr::new(b, ExprKind::Compare(CmpOp::Le, Box::new(plus(a, *hi)), Box::new(start.clone())));
                add(Expr::new(b, ExprKind::OrOr(Box::new(before), Box::new(after))));
            }
        }
        // With globals only and nothing written to slices, the first version always runs.
        let cond = cond.unwrap_or_else(|| Expr::bool(true));

        // The first version: the values in variables of their own.
        let mut first = vec![];
        let mut names = vec![];
        for (src, t) in &read {
            let h = self.p.vars.len() as VarId;
            self.p.vars.push(Var { name: ".h".into(), ty: *t, owner: self.func, addr_taken: false, captured: false, reassigned: false, changed: false, heap: false });
            let e = match *src {
                Src::Field(v, f) => {
                    let pt = self.p.vars[v as usize].ty;
                    let Kind::Pointer(st) = *self.p.types.ukind(pt) else { unreachable!() };
                    let p = Expr::new(pt, ExprKind::Var(v));
                    Expr::new(*t, ExprKind::Field(Box::new(Expr::new(st, ExprKind::Deref(Box::new(p)))), f))
                }
                Src::Global(g) => Expr::new(*t, ExprKind::Global(g)),
            };
            first.push(Stmt::Declare(h, e));
            names.push((*src, h));
        }
        let (mut body2, mut post2) = (body.clone(), post.clone());
        for list in [&mut body2, &mut post2] {
            walk_mut(list, &mut |s| s.exprs_mut(&mut |e| replace(e, &names)));
        }
        let mut fast = Stmt::Loop { label: *label, body: body2, post: post2 };
        self.rename(&mut fast);
        first.push(fast);
        self.slow.insert((self.func, *label));
        Some(Stmt::If(cond, first, vec![s.clone()]))
    }

    /// Collects what an expression reads that can be read once.
    fn reads(&self, e: &Expr, changed: &HashSet<VarId>, out: &mut Vec<(Src, Ty)>) {
        if let Some(src) = source(e) {
            let ok = match src {
                Src::Field(v, _) => self.local(v) && !changed.contains(&v),
                Src::Global(_) => true,
            };
            if ok && self.worth(e.ty) {
                if !out.iter().any(|r| r.0 == src) {
                    out.push((src, e.ty));
                }
                return;
            }
        }
        e.children(&mut |x| self.reads(x, changed, out));
    }

    /// Is a store to this place one that the first version allows? Collects the slices it writes elements of.
    fn store(&self, x: &Expr, changed: &HashSet<VarId>, copies: &HashMap<VarId, Expr>, read: &[(Src, Ty)], written: &mut Vec<Expr>) -> bool {
        match &x.kind {
            ExprKind::Var(v) => self.local(*v),
            // Parts of local variables, or of elements of written slices (`w[i].f = x`); a field read through a pointer is never
            // assigned, nor is any other field through a pointer.
            ExprKind::Field(y, _) => !matches!(y.kind, ExprKind::Deref(_)) && self.store(y, changed, copies, read, written),
            ExprKind::Index(a, _) if matches!(self.p.types.ukind(a.ty), Kind::Array(..)) => self.store(a, changed, copies, read, written),
            ExprKind::Index(s, _) if self.is_slice(s.ty) => {
                let w = match &s.kind {
                    ExprKind::Var(v) if copies.contains_key(v) => Some(copies[v].clone()),
                    ExprKind::Var(v) if self.local(*v) && !changed.contains(v) => Some((**s).clone()),
                    _ if source(s).is_some_and(|src| read.iter().any(|r| r.0 == src)) => Some((**s).clone()),
                    _ => None,
                };
                let Some(w) = w else { return false };
                if !written.iter().any(|x| same(x, &w)) {
                    written.push(w);
                }
                true
            }
            _ => false,
        }
    }

    /// Gives a copy of a loop labels of its own.
    fn rename(&mut self, s: &mut Stmt) {
        let mut own: HashMap<LabelId, LabelId> = HashMap::default();
        let one = std::slice::from_mut(s);
        walk(one, &mut |s| {
            if let Stmt::Loop { label, .. } | Stmt::Block { label, .. } = s {
                self.next += 1;
                own.insert(*label, self.next);
            }
        });
        walk_mut(one, &mut |s| {
            if let Some(l) = s.label_mut() {
                *l = own.get(l).copied().unwrap_or(*l);
            }
        });
    }
}

fn replace(e: &mut Expr, names: &[(Src, VarId)]) {
    if let Some(src) = source(e) {
        if let Some(n) = names.iter().find(|n| n.0 == src) {
            e.kind = ExprKind::Var(n.1);
            return;
        }
    }
    e.children_mut(&mut |x| replace(x, names));
}

fn same(a: &Expr, b: &Expr) -> bool {
    match (&a.kind, &b.kind) {
        (ExprKind::Var(x), ExprKind::Var(y)) => x == y,
        _ => matches!((source(a), source(b)), (Some(x), Some(y)) if x == y),
    }
}
/// Is the expression free of calls and allocations? Counts its nodes.
fn plain(e: &Expr, nodes: &mut i32) -> bool {
    use ExprKind::*;
    *nodes += 1;
    let mut ok = matches!(
        e.kind,
        Zero | Bool(_) | Int(_) | Float(_) | Complex(..) | Var(_) | Global(_) | Deref(_) | Field(..) | Index(..) | Unary(..) | Binary(..) | Compare(..) | AndAnd(..)
            | OrOr(..) | Len(_) | Cap(_) | MinMax { .. } | Addr(_) | Convert(_) | Aggregate(_) | Real(_) | Imag(_) | MakeComplex(..) | IsNil(_) | Slice(..)
    ) && !matches!(e.mem, Storage::Stack | Storage::Caller(_) | Storage::Shared);
    e.children(&mut |x| ok &= plain(x, nodes));
    ok
}
