//! Which frames with deferred calls need a checkpoint, and which call them directly at the end
//! (design/o2/01-defers.md).

use dyigo_tir::*;
use dyigo_syntax::hash::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Defers {
    /// Functions into whose frame a recovery can come back: they take a checkpoint.
    pub resumable: HashSet<FuncId>,
    /// Functions that call their deferred functions directly at the end (Level B).
    pub open: HashSet<FuncId>,
    /// For each function: whether it can recover when the panic sequence calls it.
    pub may_recover: Vec<bool>,
    /// Deferred thunks whose callee cannot recover: they need not name it (`DeferCallee`).
    pub quiet: HashSet<FuncId>,
}

/// The most defers that are called directly.
const MAX_OPEN: usize = 8;

/// What is known about which functions can be reached by func values and interface methods
/// (design/o2/05-recover-reachability.md), and the dynamic callees that wrappers forward the handshake to.
struct Known<'a> {
    p: &'a Program,
    funcs: &'a [Func],
    forwards: HashMap<FuncId, Vec<Callee>>,
    /// Interface methods, by name and signature, of which some implementation can recover.
    methods: HashSet<(String, Ty)>,
    /// Func types of which some value can recover; all of them if `any_value`.
    values: HashSet<Ty>,
    any_value: bool,
}

fn recovers(k: &Known, f: FuncId, may: &mut [Option<bool>]) -> bool {
    if let Some(m) = may[f as usize] {
        return m;
    }
    may[f as usize] = Some(true); // for cycles of wrappers
    let x = &k.funcs[f as usize];
    let m = x.token.is_some()
        || x.external
        || x.wrapper_of.is_some_and(|t| recovers(k, t, may))
        || k.forwards.get(&f).is_some_and(|l| l.iter().any(|c| callee_recovers(k, c, may)));
    may[f as usize] = Some(m);
    m
}
/// Can the function that a call of `c` reaches recover?
fn callee_recovers(k: &Known, c: &Callee, may: &mut [Option<bool>]) -> bool {
    match c {
        Callee::Static(g) | Callee::Known(g, _) => recovers(k, *g, may),
        Callee::Method(x, m) => match k.p.targets.get(&(k.p.types.under(x.ty), *m)) {
            Some(l) => l.iter().any(|g| recovers(k, *g, may)),
            None => {
                let Kind::Interface(list) = k.p.types.ukind(x.ty) else { unreachable!() };
                k.methods.contains(&list[*m])
            }
        },
        Callee::Value(e) => k.any_value || k.values.contains(&k.p.types.under(e.ty)),
    }
}

pub(crate) fn analyse(p: &Program, funcs: &[Func]) -> Defers {
    let mut forwards: HashMap<FuncId, Vec<Callee>> = HashMap::default();
    for (i, f) in funcs.iter().enumerate() {
        walk(&f.body, &mut |s| {
            if let Stmt::Forward { callee, .. } = s {
                forwards.entry(i as FuncId).or_default().push(callee.clone());
            }
        });
    }
    let mut k = Known { p, funcs, forwards, methods: HashSet::default(), values: HashSet::default(), any_value: false };
    // What func values and interface methods can reach depends on which functions recover, and that depends on it for wrappers
    // that forward to interface methods: to a fixpoint, from nothing.
    let compiled = |sym: &str| funcs.iter().any(|f| f.symbol == sym && !f.unused);
    let mut may;
    loop {
        may = vec![None; funcs.len()];
        let mut methods: HashSet<(String, Ty)> = HashSet::default();
        let mut any_method = false;
        let mut by_reflection = compiled("reflect.Value.Method") || compiled("reflect.Value.MethodByName");
        for list in p.methods.values() {
            for m in list {
                by_reflection |= m.direct.is_some();
                for f in [m.func, m.direct].into_iter().flatten() {
                    if recovers(&k, f, &mut may) {
                        methods.insert((m.name.clone(), m.sig));
                        any_method = true;
                    }
                }
            }
        }
        let values = recovering_values(p, funcs, &mut |f| recovers(&k, f, &mut may));
        // The stubs of reflect.MakeFunc call the implementation, a func([]reflect.Value) []reflect.Value, and forward the handshake to it.
        let make_func = compiled("reflect.MakeFunc") && values.iter().any(|t| p.types.name(*t) == "func([]reflect.Value) []reflect.Value");
        let any_value = by_reflection && any_method || make_func;
        if methods == k.methods && values == k.values && any_value == k.any_value {
            break;
        }
        (k.methods, k.values, k.any_value) = (methods, values, any_value);
    }
    let mut d = Defers::default();
    // Defers by the function that owns their frame: whether one can recover, and whether all can be called directly.
    let mut owners: dyigo_syntax::hash::HashMap<FuncId, (bool, bool, usize)> = Default::default();
    for (i, f) in funcs.iter().enumerate() {
        walk(&f.body, &mut |s| {
            let Stmt::Defer { frame, closure, direct, mem } = s else { return };
            let owner = p.vars[*frame as usize].owner;
            let (recover, known) = match (&closure.kind, direct) {
                (ExprKind::Func(g) | ExprKind::Closure(g), true) => (recovers(&k, *g, &mut may), true),
                (ExprKind::Closure(t) | ExprKind::Func(t), false) => {
                    let mut r = false;
                    walk(&funcs[*t as usize].body, &mut |s| {
                        if let Stmt::DeferCallee(c) = s {
                            r |= callee_recovers(&k, c, &mut may);
                        }
                    });
                    if !r {
                        d.quiet.insert(*t);
                    }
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
    d.may_recover = (0..funcs.len()).map(|f| recovers(&k, f as FuncId, &mut may)).collect();
    d
}

/// The func types whose values may be functions that can recover: of all functions whose value the program takes, other than literals
/// that are only deferred, started or called where they are written.
fn recovering_values(p: &Program, funcs: &[Func], recovers: &mut dyn FnMut(FuncId) -> bool) -> HashSet<Ty> {
    let mut taken: Vec<(Ty, FuncId)> = vec![];
    fn expr(e: &Expr, skip: *const Expr, out: &mut Vec<(Ty, FuncId)>) {
        if std::ptr::eq(e, skip) {
            return e.children(&mut |x| expr(x, std::ptr::null(), out));
        }
        if let ExprKind::Func(f) | ExprKind::Closure(f) = e.kind {
            out.push((e.ty, f));
        }
        e.children(&mut |x| expr(x, std::ptr::null(), out));
    }
    for f in funcs {
        walk(&f.body, &mut |s| {
            let skip: *const Expr = match s {
                Stmt::Defer { closure, .. } | Stmt::Go(closure) => closure,
                Stmt::Call { callee: Callee::Value(e) | Callee::Known(_, e), .. } => e,
                _ => std::ptr::null(),
            };
            s.exprs(&mut |e| expr(e, skip, &mut taken));
        });
    }
    fn data(t: Ty, d: &Data, types: &Types, out: &mut Vec<(Ty, FuncId)>) {
        match (d, types.ukind(t)) {
            (Data::Func(f), _) => out.push((t, *f)),
            (Data::Aggregate(v), Kind::Struct(fields)) => v.iter().for_each(|(i, x)| data(fields[*i as usize].ty, x, types, out)),
            (Data::Aggregate(v), Kind::Array(_, e)) => v.iter().for_each(|(_, x)| data(*e, x, types, out)),
            (Data::Iface(t, x), _) => data(*t, x, types, out),
            _ => {}
        }
    }
    for g in &p.globals {
        data(g.ty, &g.init, &p.types, &mut taken);
    }
    taken.into_iter().filter(|(_, f)| recovers(*f)).map(|(t, _)| p.types.under(t)).collect()
}
