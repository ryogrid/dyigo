//! The parts of a function in which its variables are in use, so that LLVM can put several into the
//! same place of the frame. That matters for large structs, which stay in memory.

use dyigo_syntax::hash::HashMap;
use dyigo_tir::*;

/// Variables that begin before a statement and end after it.
#[derive(Default)]
pub(crate) struct Ranges {
    pub begin: HashMap<*const Stmt, Vec<VarId>>,
    pub end: HashMap<*const Stmt, Vec<VarId>>,
}

/// The statements of a list, from the first to the last one, that refer to a variable.
#[derive(Clone, Copy)]
struct Use {
    list: usize,
    first: usize,
    last: usize,
}

struct Walk<'a> {
    /// For each list of statements: the list around it, the index of the statement there, and its depth.
    lists: Vec<(usize, usize, u32)>,
    uses: HashMap<VarId, Use>,
    wanted: &'a dyn Fn(VarId) -> bool,
    bodies: Vec<&'a [Stmt]>,
    labels: Vec<LabelId>,
    /// There is a jump back to a label.
    loops: bool,
}

/// Finds the ranges of the variables that are `wanted`.
pub(crate) fn ranges(body: &[Stmt], wanted: &dyn Fn(VarId) -> bool) -> Ranges {
    let mut w = Walk { lists: vec![], uses: HashMap::default(), wanted, bodies: vec![], labels: vec![], loops: false };
    w.list(body, (0, 0, 0));
    let mut out = Ranges::default();
    if w.loops {
        return out; // what a jump brings back into use is not worth finding
    }
    for (v, u) in &w.uses {
        let list = w.bodies[u.list];
        // Nothing must be left from the last iteration of a loop: the first statement sets it.
        if sets(&list[u.first], *v) {
            out.begin.entry(&list[u.first]).or_default().push(*v);
            out.end.entry(&list[u.last]).or_default().push(*v);
        }
    }
    out.begin.values_mut().chain(out.end.values_mut()).for_each(|l| l.sort());
    out
}

/// Does the statement give the variable a value without reading it?
fn sets(s: &Stmt, v: VarId) -> bool {
    let mut read = false;
    s.exprs(&mut |e| variables(e, &mut |u| read |= u == v));
    let mut set = matches!(s, Stmt::Declare(u, _) if *u == v);
    s.dsts(&mut |u| set |= u == v);
    set && !read
}

pub(crate) fn variables(e: &Expr, f: &mut dyn FnMut(VarId)) {
    if let ExprKind::Var(v) = e.kind {
        f(v);
    }
    e.children(&mut |x| variables(x, f));
}

impl<'a> Walk<'a> {
    fn list(&mut self, body: &'a [Stmt], place: (usize, usize, u32)) {
        let id = self.lists.len();
        self.lists.push(place);
        self.bodies.push(body);
        for (i, s) in body.iter().enumerate() {
            match s {
                Stmt::Label(l) => self.labels.push(*l),
                Stmt::Goto(l) => self.loops |= self.labels.contains(l),
                _ => {}
            }
            let mut found = vec![];
            s.exprs(&mut |e| variables(e, &mut |v| found.push(v)));
            s.dsts(&mut |v| found.push(v));
            if let Stmt::Declare(v, _) | Stmt::Defer { frame: v, .. } | Stmt::MapIterNext { it: v, .. } | Stmt::Recover { token: Some(v), .. } = s {
                found.push(*v);
            }
            for v in found.into_iter().filter(|v| (self.wanted)(*v)) {
                let new = Use { list: id, first: i, last: i };
                let u = match self.uses.get(&v) {
                    Some(old) => self.join(*old, new),
                    None => new,
                };
                self.uses.insert(v, u);
            }
            let blocks: [&'a [Stmt]; 2] = match s {
                Stmt::If(_, a, b) | Stmt::Loop { body: a, post: b, .. } => [a, b],
                Stmt::Block { body, .. } | Stmt::Inlined { body, .. } => [body, &[]],
                _ => [&[], &[]],
            };
            for b in blocks {
                if !b.is_empty() {
                    self.list(b, (id, i, place.2 + 1));
                }
            }
        }
    }
    /// The smallest range with both.
    fn join(&self, mut a: Use, mut b: Use) -> Use {
        while a.list != b.list {
            let x = if self.lists[a.list].2 >= self.lists[b.list].2 { &mut a } else { &mut b };
            let (list, i, _) = self.lists[x.list];
            *x = Use { list, first: i, last: i };
        }
        Use { list: a.list, first: a.first.min(b.first), last: a.last.max(b.last) }
    }
}
