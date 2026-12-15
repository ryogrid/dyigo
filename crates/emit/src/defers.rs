//! Which frames with deferred calls need a checkpoint, and which call them directly at the end
//! (design/o2/01-defers.md).

use dyigo_tir::*;
use dyigo_syntax::hash::HashSet;

#[derive(Default)]
pub(crate) struct Defers {
    /// Functions into whose frame a recovery can come back: they take a checkpoint.
    pub resumable: HashSet<FuncId>,
    /// Functions that call their deferred functions directly at the end (Level B).
    pub open: HashSet<FuncId>,
    /// For each function: whether it can recover when the panic sequence calls it.
    pub may_recover: Vec<bool>,
}

/// The most defers that are called directly.
const MAX_OPEN: usize = 8;

pub(crate) fn analyse(p: &Program, funcs: &[Func]) -> Defers {
    let mut may = vec![None; funcs.len()];
    fn recovers(funcs: &[Func], f: FuncId, may: &mut [Option<bool>]) -> bool {
        if let Some(m) = may[f as usize] {
            return m;
        }
        may[f as usize] = Some(true); // for cycles of wrappers
        let x = &funcs[f as usize];
        let m = x.token.is_some() || x.external || x.wrapper_of.is_some_and(|t| recovers(funcs, t, may));
        may[f as usize] = Some(m);
        m
    }
    let mut d = Defers::default();
    // Defers by the function that owns their frame: whether one can recover, and whether all can be called directly.
    let mut owners: dyigo_syntax::hash::HashMap<FuncId, (bool, bool, usize)> = Default::default();
    for (i, f) in funcs.iter().enumerate() {
        walk(&f.body, &mut |s| {
            let Stmt::Defer { frame, closure, direct, mem } = s else { return };
            let owner = p.vars[*frame as usize].owner;
            let (recover, known) = match (&closure.kind, direct) {
                (ExprKind::Func(g) | ExprKind::Closure(g), true) => (recovers(funcs, *g, &mut may), true),
                (ExprKind::Closure(t) | ExprKind::Func(t), false) => {
                    let mut r = false;
                    walk(&funcs[*t as usize].body, &mut |s| {
                        if let Stmt::DeferCallee(c) = s {
                            r |= match c {
                                Callee::Static(g) | Callee::Known(g, _) => recovers(funcs, *g, &mut may),
                                Callee::Method(x, m) => p.targets.get(&(p.types.under(x.ty), *m)).is_none_or(|l| l.iter().any(|g| recovers(funcs, *g, &mut may))),
                                Callee::Value(_) => true,
                            };
                        }
                    });
                    (r, true)
                }
                _ => (true, false),
            };
            let e = owners.entry(owner).or_insert((false, true, 0));
            e.0 |= recover;
            e.1 &= known && *mem == Storage::Stack && owner == i as FuncId;
            e.2 += 1;
        });
    }
    for (f, (recover, known, n)) in owners {
        if recover {
            d.resumable.insert(f);
        } else if known && n <= MAX_OPEN {
            d.open.insert(f);
        }
    }
    d.may_recover = (0..funcs.len()).map(|f| recovers(funcs, f as FuncId, &mut may)).collect();
    d
}
