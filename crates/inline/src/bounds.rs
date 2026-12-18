//! Loops without checks of indices, in front of LLVM.
//!
//! ```text
//!     for i := a; i < n; i++ { t += s[i] }
//! ```
//!
//! becomes
//!
//! ```text
//!     if a >= 0 && n <= len(s) { the same loop, where s[i] is known to be in range } else { the loop }
//! ```
//!
//! if nothing in the loop changes `i`, `n` and `s` otherwise. LLVM removes many checks itself, but it cannot decide to have two
//! loops, and does not use vectors for sums as long as a check can leave the loop. Its pass for this, `irce`, works on all loops, of which
//! most run a few times only: that made goopg larger and slower. So this is only for innermost, small
//! loops without calls. The official compiler has nothing like it.

use dyigo_tir::*;
use dyigo_tir::hash::{HashMap, HashSet};

/// The most nodes of a loop that gets a second version.
const MAX_NODES: i32 = 150;

/// Runs after the escape analysis, which would take the two versions for different loops.
pub fn split_loops(p: &mut Program) {
    let mut next = 0;
    for f in &mut p.funcs {
        walk_mut(&mut f.body, &mut |s| next = s.label_mut().map_or(next, |l| next.max(*l)));
    }
    // First the headers of slices, so that the loops here see them as variables (design/llvm-hints/07).
    let skip = if std::env::var_os("DYIGO_NO_HOIST").is_none() { super::hoist::hoist_headers(p, &mut next) } else { HashSet::default() };
    let mut funcs = std::mem::take(&mut p.funcs);
    for (id, f) in funcs.iter_mut().enumerate().filter(|(_, f)| !super::in_runtime(&f.package)) {
        let mut b = Splitter { p, next, skip: &skip, func: id as FuncId };
        b.list(&mut f.body);
        next = b.next;
    }
    p.funcs = funcs;
}

struct Splitter<'a> {
    p: &'a Program,
    next: LabelId,
    /// Loops that run only if something overlaps (hoist.rs): not worth a third and fourth version.
    skip: &'a HashSet<(FuncId, LabelId)>,
    func: FuncId,
}

/// What a loop does with its counter.
struct Counted {
    counter: VarId,
    /// The counter is less than this in the body.
    limit: Expr,
    /// Or equal.
    inclusive: bool,
}

impl Splitter<'_> {
    fn list(&mut self, list: &mut [Stmt]) {
        for s in list {
            if let Stmt::Loop { label, body, post } = s {
                if self.skip.contains(&(self.func, *label)) {
                    continue;
                }
                if let Some((cond, fast)) = self.split(body, post) {
                    let Stmt::Loop { label, post, .. } = &*s else { unreachable!() };
                    let mut fast = Stmt::Loop { label: *label, body: fast, post: post.clone() };
                    self.rename(&mut fast);
                    let slow = std::mem::replace(s, Stmt::Return);
                    *s = Stmt::If(cond, vec![fast], vec![slow]);
                    continue;
                }
            }
            s.blocks_mut(&mut |b| self.list(b));
        }
    }
    /// Gives a copy of a loop labels of its own.
    fn rename(&mut self, s: &mut Stmt) {
        // Only those that are in it: others can be left or continued from here.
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

    /// The condition for the version without checks, and its body.
    fn split(&self, body: &[Stmt], post: &[Stmt]) -> Option<(Expr, Vec<Stmt>)> {
        let mut changed = HashSet::default();
        let mut nodes = 0;
        for list in [body, post] {
            let mut ok = true;
            walk(list, &mut |s| {
                ok &= matches!(s, Stmt::At(_) | Stmt::Declare(..) | Stmt::Assign(..) | Stmt::If(..) | Stmt::Block { .. } | Stmt::Inlined { .. } | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return);
                if let Stmt::Declare(v, _) = s {
                    changed.insert(*v);
                }
                if let Stmt::Assign(Some(x), _) = s {
                    changed.extend(root(x));
                }
                s.exprs(&mut |e| ok &= plain(e, &mut nodes));
            });
            if !ok {
                return None;
            }
        }
        if nodes > MAX_NODES {
            return None;
        }
        let c = self.counted(body, post, &changed)?;
        // Other names of the counter: variables declared as copies, as in range loops.
        let mut names = vec![c.counter];
        for s in body {
            if let Stmt::Declare(v, Expr { kind: ExprKind::Var(i), .. }) = s {
                if *i == c.counter && !self.p.vars[*v as usize].reassigned && self.local(*v) {
                    names.push(*v);
                }
            }
        }

        // For each slice, the largest distance in front of the counter; and the largest behind it.
        let (mut slices, mut back): (Vec<(Expr, i64)>, i64) = (vec![], 0);
        let mut fast = body.to_vec();
        walk_mut(&mut fast, &mut |s| {
            s.exprs_mut(&mut |e| self.mark(e, &names, &changed, &mut slices, &mut back));
        });
        if slices.is_empty() {
            return None;
        }
        let int = Basic::Int.ty();
        let t = Basic::Bool.ty();
        let i = Expr::new(int, ExprKind::Var(c.counter));
        let compare = |op, a: Expr, b: Expr| Expr::new(t, ExprKind::Compare(op, Box::new(a), Box::new(b)));
        let mut cond = compare(CmpOp::Ge, i, Expr::int(int, back));
        for (s, ahead) in slices {
            let n = match self.p.types.ukind(s.ty) {
                Kind::Array(n, _) => Expr::int(int, n - ahead),
                _ => {
                    let n = Expr::new(int, ExprKind::Len(Box::new(s)));
                    if ahead == 0 { n } else { Expr::new(int, ExprKind::Binary(BinOp::Sub, Box::new(n), Box::new(Expr::int(int, ahead)))) }
                }
            };
            let op = if c.inclusive { CmpOp::Lt } else { CmpOp::Le };
            cond = Expr::new(t, ExprKind::AndAnd(Box::new(cond), Box::new(compare(op, c.limit.clone(), n))));
        }
        Some((cond, fast))
    }

    /// A variable that only the function itself changes, by its name.
    fn local(&self, v: VarId) -> bool {
        let x = &self.p.vars[v as usize];
        !x.addr_taken && !(x.captured && x.changed)
    }
    /// Is it the same in all rounds of the loop?
    fn fixed(&self, e: &Expr, changed: &HashSet<VarId>) -> bool {
        match &e.kind {
            ExprKind::Int(_) => true,
            ExprKind::Var(v) => self.local(*v) && !changed.contains(v),
            ExprKind::Field(x, _) | ExprKind::Len(x) => self.fixed(x, changed),
            ExprKind::Binary(BinOp::Add | BinOp::Sub, x, y) => self.fixed(x, changed) && small(y).is_some(),
            _ => false,
        }
    }

    /// Recognises loops that begin with `if !(i < n) { break }` and end with `i += k`.
    fn counted(&self, body: &[Stmt], post: &[Stmt], changed: &HashSet<VarId>) -> Option<Counted> {
        let int = |t: Ty| self.p.types.basic(t) == Some(Basic::Int);
        let first = body.iter().find(|s| !matches!(s, Stmt::At(_)))?;
        let Stmt::If(c, then, els) = first else { return None };
        if !els.is_empty() || !matches!(then[..], [Stmt::Break(_)]) {
            return None;
        }
        let (stay, c) = match &c.kind {
            ExprKind::Unary(UnOp::Not, c) => (true, &**c),
            _ => (false, c),
        };
        let ExprKind::Compare(op, x, n) = &c.kind else { return None };
        let inclusive = match (stay, op) {
            (true, CmpOp::Lt) | (false, CmpOp::Ge) => false,
            (true, CmpOp::Le) | (false, CmpOp::Gt) => true,
            _ => return None,
        };
        let ExprKind::Var(i) = x.kind else { return None };
        if !int(x.ty) || !self.local(i) || !self.fixed(n, changed) {
            return None;
        }
        // The only change.
        let mut sets = 0;
        for list in [body, post] {
            walk(list, &mut |s| match s {
                Stmt::Declare(v, e) if *v == i => sets += !matches!(e.kind, ExprKind::Var(u) if u == i) as u32,
                Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), _) if *v == i => sets += 1,
                _ => {}
            });
        }
        let step = post.iter().any(|s| match s {
            Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), e) if *v == i => match &e.kind {
                ExprKind::Binary(BinOp::Add, a, b) => {
                    matches!(a.kind, ExprKind::Var(u) if u == i) && small(b).is_some_and(|k| k > 0)
                }
                _ => false,
            },
            _ => false,
        });
        (step && sets == 1).then(|| Counted { counter: i, limit: (**n).clone(), inclusive })
    }

    /// Marks the elements that are in range if the condition holds.
    fn mark(&self, e: &mut Expr, names: &[VarId], changed: &HashSet<VarId>, slices: &mut Vec<(Expr, i64)>, back: &mut i64) {
        e.children_mut(&mut |x| self.mark(x, names, changed, slices, back));
        let ExprKind::Index(x, i) = &e.kind else { return };
        let name = |e: &Expr| matches!(e.kind, ExprKind::Var(v) if names.contains(&v));
        let distance = match &i.kind {
            _ if name(i) => Some(0),
            ExprKind::Binary(BinOp::Add, a, b) if name(a) => small(b),
            ExprKind::Binary(BinOp::Sub, a, b) if name(a) => small(b).map(|k| -k),
            _ => None,
        };
        let Some(d) = distance else { return };
        let array = matches!(self.p.types.ukind(x.ty), Kind::Array(..));
        // The elements of an array may change, its length does not.
        if !(array && root(x).is_some_and(|v| self.local(v)) || self.fixed(x, changed)) {
            return;
        }
        match slices.iter_mut().find(|s| same(&s.0, x)) {
            Some(s) => s.1 = s.1.max(d),
            None => slices.push(((**x).clone(), d.max(0))),
        }
        *back = (*back).max(-d);
        e.mem = Storage::Stack; // see `Expr::mem`
    }
}

/// A constant that is far from overflowing anything.
fn small(e: &Expr) -> Option<i64> {
    match &e.kind {
        ExprKind::Int(n) => i64::try_from(n).ok().filter(|n| (0..1 << 30).contains(n)),
        _ => None,
    }
}
/// The variable that a place is a part of.
fn root(e: &Expr) -> Option<VarId> {
    match &e.kind {
        ExprKind::Var(v) => Some(*v),
        ExprKind::Field(x, _) | ExprKind::Index(x, _) => root(x),
        _ => None,
    }
}
fn same(a: &Expr, b: &Expr) -> bool {
    match (&a.kind, &b.kind) {
        (ExprKind::Var(x), ExprKind::Var(y)) => x == y,
        (ExprKind::Field(x, i), ExprKind::Field(y, j)) => i == j && same(x, y),
        _ => false,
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
