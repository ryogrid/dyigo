//! Which variables are dead at calls that collect garbage explicitly.
//!
//! The collector scans stacks conservatively, so whatever a variable held keeps an object
//! alive even if the variable is not used any more. Programs that call runtime.GC often rely
//! on the opposite, as gc knows precisely what is live. Functions calling it, directly or
//! through others, therefore keep their variables in memory and clear the dead ones before
//! the call.

use dyigo_tir::*;
use std::collections::{HashMap, HashSet};

/// The functions that call runtime.GC, by static calls.
pub fn collecting(funcs: &[Func]) -> HashSet<FuncId> {
    let mut callers: HashMap<FuncId, Vec<FuncId>> = HashMap::new();
    for (i, f) in funcs.iter().enumerate() {
        walk(&f.body, &mut |s| {
            if let Stmt::Call { callee: Callee::Static(c), .. } = s {
                callers.entry(*c).or_default().push(i as FuncId);
            }
        });
    }
    let mut queue: Vec<_> = funcs.iter().position(|f| f.symbol == "runtime.GC").into_iter().map(|i| i as FuncId).collect();
    let mut found = HashSet::new();
    while let Some(f) = queue.pop() {
        if found.insert(f) {
            queue.extend(callers.get(&f).into_iter().flatten());
        }
    }
    found
}

#[derive(Default)]
struct Uses {
    /// The current position; statements are counted in the order of the text.
    at: usize,
    uses: HashMap<VarId, Vec<usize>>,
    declared: HashMap<VarId, Vec<usize>>,
    /// Positions of loops, including those made by jumps back to a label.
    loops: Vec<(usize, usize)>,
    /// Calls that collect, and whether they pass a uintptr: that can stand for a pointer, which
    /// must live as long (`//go:uintptrescapes`).
    calls: Vec<(*const Stmt, usize, bool)>,
    labels: HashMap<LabelId, usize>,
    gotos: Vec<(LabelId, usize)>,
}

/// For each call of a function in `collecting`, the variables that are dead then. `None` if
/// there is no such call.
pub fn dead_variables(p: &Program, f: &Func, collecting: &HashSet<FuncId>) -> Option<HashMap<*const Stmt, Vec<VarId>>> {
    let mut u = Uses::default();
    u.stmts(p, &f.body, collecting);
    if u.calls.is_empty() {
        return None;
    }
    let back = u.gotos.iter().map(|(l, at)| (u.labels[l], *at)).filter(|(label, at)| label < at);
    u.loops.extend(back.collect::<Vec<_>>());
    let vars: HashSet<VarId> = u.uses.keys().chain(u.declared.keys()).chain(&f.params).copied().collect();
    let keep = |v: &VarId| f.results.contains(v) || f.captures.contains(v) || f.frame == Some(*v) || f.token == Some(*v);
    let none = vec![];
    let mut out = HashMap::new();
    for (call, at, uintptr) in &u.calls {
        let dead = |v: &VarId| {
            let uses = u.uses.get(v).unwrap_or(&none);
            let declared = u.declared.get(v).unwrap_or(&none);
            let within = |l: &(usize, usize), x: &usize| (l.0..=l.1).contains(x);
            // The next iteration uses it, unless it gets a new instance.
            let repeats = |l: &(usize, usize)| within(l, at) && uses.iter().any(|x| within(l, x)) && !declared.iter().any(|x| within(l, x));
            let kept = *uintptr && p.types.basic(p.vars[*v as usize].ty) == Some(Basic::UnsafePointer);
            !kept && !uses.iter().any(|x| x >= at) && !u.loops.iter().any(repeats)
        };
        let mut list: Vec<_> = vars.iter().filter(|v| !keep(v) && dead(v)).copied().collect();
        list.sort();
        out.insert(*call, list);
    }
    Some(out)
}

impl Uses {
    fn stmts(&mut self, p: &Program, list: &[Stmt], collecting: &HashSet<FuncId>) {
        for s in list {
            self.at += 1;
            let boxed = |v: VarId| p.vars[v as usize].boxed();
            each_expr(s, &mut |e| match (s, &e.kind) {
                // Only overwritten.
                (Stmt::Assign(Some(place), _), ExprKind::Var(v)) if std::ptr::eq(place, e) && !boxed(*v) => {}
                _ => self.expr(p, e),
            });
            if let Stmt::Declare(v, _) = s {
                self.declared.entry(*v).or_default().push(self.at);
            }
            match s {
                Stmt::Label(l) => drop(self.labels.insert(*l, self.at)),
                Stmt::Goto(l) => self.gotos.push((*l, self.at)),
                _ => {}
            }
            each_dst(s, &mut |v| {
                self.declared.entry(v).or_default().push(self.at);
                if boxed(v) {
                    self.uses.entry(v).or_default().push(self.at);
                }
            });
            each_var(s, &mut |v| self.uses.entry(v).or_default().push(self.at));
            if let Stmt::Call { callee: Callee::Static(c), args, .. } = s {
                if collecting.contains(c) {
                    let uintptr = |t: Ty| p.types.basic(t) == Some(Basic::Uintptr);
                    let passed = args.iter().any(|a| uintptr(a.ty) || matches!(p.types.ukind(a.ty), Kind::Slice(e) if uintptr(*e)));
                    // Its arguments are loaded before the variables are cleared.
                    self.calls.push((s, self.at + 1, passed));
                    self.at += 1;
                }
            }
            match s {
                Stmt::If(_, a, b) => {
                    self.stmts(p, a, collecting);
                    self.stmts(p, b, collecting);
                }
                Stmt::Loop { body, post, .. } => {
                    let start = self.at;
                    self.stmts(p, body, collecting);
                    self.stmts(p, post, collecting);
                    self.loops.push((start, self.at));
                }
                Stmt::Block { body, .. } => self.stmts(p, body, collecting),
                _ => {}
            }
        }
    }
    fn expr(&mut self, p: &Program, e: &Expr) {
        match &e.kind {
            ExprKind::Var(v) => self.uses.entry(*v).or_default().push(self.at),
            ExprKind::Closure(f) => {
                for v in &p.funcs[*f as usize].captures {
                    self.uses.entry(*v).or_default().push(self.at);
                }
            }
            _ => {}
        }
        e.children(&mut |x| self.expr(p, x));
    }
}

fn walk(list: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for s in list {
        f(s);
        match s {
            Stmt::If(_, a, b) => {
                walk(a, f);
                walk(b, f);
            }
            Stmt::Loop { body, post, .. } => {
                walk(body, f);
                walk(post, f);
            }
            Stmt::Block { body, .. } => walk(body, f),
            _ => {}
        }
    }
}

/// The expressions of a statement itself.
fn each_expr(s: &Stmt, f: &mut dyn FnMut(&Expr)) {
    let callee = |c: &Callee, f: &mut dyn FnMut(&Expr)| if let Callee::Value(e) | Callee::Method(e, _) = c { f(e) };
    match s {
        Stmt::At(_) | Stmt::Loop { .. } | Stmt::Block { .. } | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Label(_) | Stmt::Goto(_)
        | Stmt::Return | Stmt::Recover { .. } | Stmt::MapIterNext { .. } => {}
        Stmt::Declare(_, e) | Stmt::If(e, ..) | Stmt::Go(e) | Stmt::Panic(e) | Stmt::Close(e) | Stmt::Clear(e) | Stmt::PanicRangeState(e) => f(e),
        Stmt::Defer { closure, .. } => f(closure),
        Stmt::Assign(place, e) => {
            place.iter().for_each(&mut *f);
            f(e);
        }
        Stmt::Call { callee: c, args, .. } => {
            args.iter().for_each(&mut *f);
            callee(c, f);
        }
        Stmt::DeferCallee(c) => callee(c, f),
        Stmt::Print { args, .. } => args.iter().for_each(f),
        Stmt::Send(a, b) => {
            f(a);
            f(b);
        }
        Stmt::Recv { chan, .. } => f(chan),
        Stmt::Select { cases, .. } => {
            for c in cases {
                f(&c.chan);
                c.send.iter().for_each(&mut *f);
            }
        }
        Stmt::TypeAssert { x, .. } => f(x),
        Stmt::MakeSlice { len, cap, .. } => {
            f(len);
            f(cap);
        }
        Stmt::MakeMap { hint, .. } => hint.iter().for_each(f),
        Stmt::MakeChan { size, .. } => size.iter().for_each(f),
        Stmt::MapGet { map, key, .. } | Stmt::MapDelete { map, key } => {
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
            elems.iter().for_each(&mut *f);
            spread.iter().for_each(f);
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

/// Variables that a statement sets.
fn each_dst(s: &Stmt, f: &mut dyn FnMut(VarId)) {
    match s {
        Stmt::Call { dsts, .. } => dsts.iter().flatten().for_each(|v| f(*v)),
        Stmt::Recv { dst, ok, .. } | Stmt::TypeAssert { dst, ok, .. } | Stmt::MapGet { dst, ok, .. } => dst.iter().chain(ok).for_each(|v| f(*v)),
        Stmt::Recover { dst, .. } | Stmt::Copy { dst, .. } => dst.iter().for_each(|v| f(*v)),
        Stmt::Select { cases, chosen, ok, .. } => {
            cases.iter().filter_map(|c| c.dst).for_each(&mut *f);
            f(*chosen);
            f(*ok);
        }
        Stmt::MakeSlice { dst, .. } | Stmt::MakeMap { dst, .. } | Stmt::MakeChan { dst, .. } | Stmt::Append { dst, .. } => f(*dst),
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

/// Variables that a statement uses other than in expressions.
fn each_var(s: &Stmt, f: &mut dyn FnMut(VarId)) {
    match s {
        Stmt::Defer { frame, .. } => f(*frame),
        Stmt::MapIterNext { it, .. } => f(*it),
        Stmt::Recover { token, .. } => token.iter().for_each(|v| f(*v)),
        _ => {}
    }
}
