//! Which variables are dead at calls that collect garbage explicitly.
//!
//! The collector scans stacks conservatively, so whatever a variable held keeps an object
//! alive even if the variable is not used any more. Programs that call runtime.GC often rely
//! on the opposite, as gc knows precisely what is live. Functions calling it, directly or
//! through others, therefore keep their variables in memory and clear the dead ones before
//! the call.

use dyigo_tir::*;
use dyigo_syntax::hash::{HashMap, HashSet};

#[derive(Default)]
struct Uses {
    /// The current position; statements are counted in the order of the text.
    at: usize,
    uses: HashMap<VarId, Vec<usize>>,
    declared: HashMap<VarId, Vec<usize>>,
    /// Positions of loops, including those made by jumps back to a label.
    loops: Vec<(usize, usize)>,
    /// Calls that collect.
    calls: Vec<(*const Stmt, usize)>,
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
    let mut out = HashMap::default();
    for (call, at) in &u.calls {
        let dead = |v: &VarId| {
            let uses = u.uses.get(v).unwrap_or(&none);
            let declared = u.declared.get(v).unwrap_or(&none);
            let within = |l: &(usize, usize), x: &usize| (l.0..=l.1).contains(x);
            // The next iteration uses it, unless it gets a new instance.
            let repeats = |l: &(usize, usize)| within(l, at) && uses.iter().any(|x| within(l, x)) && !declared.iter().any(|x| within(l, x));
            !uses.iter().any(|x| x >= at) && !u.loops.iter().any(repeats)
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
            let by_ref = |v: VarId| p.vars[v as usize].by_ref();
            s.exprs(&mut |e| match (s, &e.kind) {
                // Only overwritten.
                (Stmt::Assign(Some(place), _), ExprKind::Var(v)) if std::ptr::eq(place, e) && !by_ref(*v) => {}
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
            s.dsts(&mut |v| {
                self.declared.entry(v).or_default().push(self.at);
                if by_ref(v) {
                    self.uses.entry(v).or_default().push(self.at);
                }
            });
            each_var(s, &mut |v| self.uses.entry(v).or_default().push(self.at));
            if let Stmt::Call { callee: Callee::Static(c), .. } = s {
                if collecting.contains(c) {
                    // Its arguments are loaded before the variables are cleared.
                    self.calls.push((s, self.at + 1));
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
                Stmt::Block { body, .. } | Stmt::Inlined { body, .. } => self.stmts(p, body, collecting),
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

/// Variables that a statement uses other than in expressions.
fn each_var(s: &Stmt, f: &mut dyn FnMut(VarId)) {
    match s {
        Stmt::Defer { frame, .. } => f(*frame),
        Stmt::MapIterNext { it, .. } => f(*it),
        Stmt::Recover { token, .. } => token.iter().for_each(|v| f(*v)),
        _ => {}
    }
}
