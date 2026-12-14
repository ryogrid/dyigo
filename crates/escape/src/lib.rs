//! Escape analysis: decides which variables and allocations can be in stack frames.
//! Oracle: cmd/compile/internal/escape.
//!
//! Functions are analysed bottom-up, mutually recursive ones together. What a function does
//! with its parameters is summarised in `Leaks`, which depends only on the function and those
//! it refers to, so that the code of a library is the same in all programs.

mod graph;
mod variant;

use dyigo_tir::*;
use graph::*;
use dyigo_tir::hash::HashMap;

/// Sizes in bytes up to which variables and other allocations are on the stack.
/// Oracle: cmd/compile/internal/ir/cfg.go.
const MAX_VAR: u64 = 128 << 10;
const MAX_IMPLICIT: u64 = 64 << 10;
/// The same for values in interfaces (walk/convert.go).
const MAX_IFACE: u64 = 1024;

/// A decision, for comparison with those that gc prints with -m.
pub struct Decision {
    pub pos: u32,
    pub what: String,
}

/// Sets `Var::heap` and all `Storage` of the program, and `Program::collecting`.
/// Adds all decisions to `log`, if given.
pub fn analyze(p: &mut Program, log: Option<&mut Vec<Decision>>) {
    p.collecting = collecting(&p.funcs);
    let mut funcs = std::mem::take(&mut p.funcs);
    let mut heap = vec![];
    let first = funcs.len();
    let mut next_label = 0;
    for f in &mut funcs {
        walk_mut(&mut f.body, &mut |s| next_label = s.label_mut().map_or(next_label, |l| next_label.max(*l)));
    }
    let mut new_vars;
    {
        let mut a = Analysis {
            unique: funcs.iter().position(|f| f.symbol == "unique.Make[string]").map(|i| i as FuncId),
            p, funcs: &mut funcs, done: vec![], leaks: vec![], returns: vec![], calls: vec![], variants: HashMap::default(), new_vars: vec![], next_label, at: std::ptr::null(), g: Graph::new(), vars: HashMap::default(), assigned: HashMap::default(), constants: HashMap::default(),
            pointers: HashMap::default(), stores: vec![], contents: HashMap::default(), grown: HashMap::default(), sites: vec![], log, track: true, func: 0, depth: 1, looping: vec![],
        };
        a.done = vec![false; a.funcs.len()];
        a.leaks = vec![vec![]; a.funcs.len()];
        a.returns = vec![vec![]; a.funcs.len()];
        for batch in order(components(a.funcs), a.funcs, &a.p.types, &a.p.targets) {
            a.batch(&batch, &mut heap);
        }
        new_vars = a.new_vars;
    }
    variant::drop_unused(&mut funcs, first, &mut new_vars);
    p.funcs = funcs;
    p.vars.extend(new_vars);
    for v in heap {
        p.vars[v as usize].heap = true;
    }
}

/// Puts components such that also the methods that calls of interfaces can reach come before their callers,
/// as far as calls do not form circles. `list` has callees first.
fn order(list: Vec<Vec<FuncId>>, funcs: &[Func], types: &Types, targets: &HashMap<(Ty, usize), Vec<FuncId>>) -> Vec<Vec<FuncId>> {
    use std::collections::BTreeSet;
    let mut of = vec![0; funcs.len()];
    for (i, c) in list.iter().enumerate() {
        c.iter().for_each(|f| of[*f as usize] = i);
    }
    // Components that have to come before, and those that should.
    let (mut hard, mut soft): (Vec<BTreeSet<usize>>, Vec<BTreeSet<usize>>) = (vec![], vec![]);
    for (i, c) in list.iter().enumerate() {
        let (mut h, mut s) = (BTreeSet::new(), BTreeSet::new());
        for f in c {
            callees(&funcs[*f as usize], &mut |g| h.extend([of[g as usize]]));
            walk(&funcs[*f as usize].body, &mut |x| {
                if let Stmt::Call { callee: Callee::Method(x, i), .. } = x {
                    s.extend(targets.get(&(types.under(x.ty), *i)).into_iter().flatten().map(|g| of[*g as usize]));
                }
            });
        }
        h.remove(&i);
        s.remove(&i);
        hard.push(h);
        soft.push(s);
    }
    let callers = |deps: &[BTreeSet<usize>]| {
        let mut out = vec![vec![]; deps.len()];
        deps.iter().enumerate().for_each(|(i, d)| d.iter().for_each(|g| out[*g].push(i)));
        out
    };
    let (before, wanted) = (callers(&hard), callers(&soft));
    let (mut hard, mut soft): (Vec<_>, Vec<_>) = (hard.iter().map(|d| d.len()).collect(), soft.iter().map(|d| d.len()).collect());
    let mut ready: BTreeSet<(usize, usize)> = (0..list.len()).filter(|i| hard[*i] == 0).map(|i| (soft[i], i)).collect();
    let mut list: Vec<_> = list.into_iter().map(Some).collect();
    let mut out = vec![];
    let mut done = vec![false; list.len()];
    while let Some((_, i)) = ready.pop_first() {
        done[i] = true;
        out.extend(list[i].take());
        for g in &wanted[i] {
            let was = ready.remove(&(soft[*g], *g));
            soft[*g] -= 1;
            if was {
                ready.insert((soft[*g], *g));
            }
        }
        for g in &before[i] {
            hard[*g] -= 1;
            if hard[*g] == 0 {
                ready.insert((soft[*g], *g));
            }
        }
    }
    assert!(done.iter().all(|d| *d), "components are not in order");
    out
}

/// The functions that call runtime.GC, by static calls. Package reflect does it only in its own
/// tests (`callGC`).
fn collecting(funcs: &[Func]) -> dyigo_tir::hash::HashSet<FuncId> {
    let mut callers: HashMap<FuncId, Vec<FuncId>> = HashMap::default();
    for (i, f) in funcs.iter().enumerate().filter(|f| f.1.package != "reflect") {
        walk(&f.body, &mut |s| {
            if let Stmt::Call { callee: Callee::Static(c), .. } = s {
                callers.entry(*c).or_default().push(i as FuncId);
            }
        });
    }
    let mut queue: Vec<_> = funcs.iter().position(|f| f.symbol == "runtime.GC").into_iter().map(|i| i as FuncId).collect();
    let mut found = dyigo_tir::hash::HashSet::default();
    while let Some(f) = queue.pop() {
        if found.insert(f) {
            queue.extend(callers.get(&f).into_iter().flatten());
        }
    }
    found
}

#[derive(Clone, Copy)]
enum Source {
    Func(FuncId),
    Var(VarId),
}

/// Where a pointer, slice or the like can come from.
#[derive(Clone, Copy, PartialEq)]
enum Pointer {
    /// The same as a variable holds.
    Var(VarId),
    /// The address of a variable.
    Addr(VarId),
    /// An allocation of a function.
    Site(FuncId, u32),
    /// The array that an append to the variable has made, see `grown`.
    Grown(FuncId, u32),
}

#[derive(Default)]
struct VarInfo {
    loc: LocId,
    /// Depth of the innermost declaration and that of the outermost other use.
    declared: Option<i32>,
    used: Option<i32>,
    /// What the variable held in the last iteration, for variables that loops declare anew.
    carried: Option<LocId>,
}

struct Analysis<'a> {
    p: &'a Program,
    funcs: &'a mut Vec<Func>,
    done: Vec<bool>,
    /// For each function and parameter.
    leaks: Vec<Vec<Leaks>>,

    /// The same for the variant of a function that returns new objects in memory of the caller; empty if there is none.
    returns: Vec<Vec<Leaks>>,
    calls: Vec<variant::Call>,
    variants: HashMap<FuncId, variant::Variant>,
    new_vars: Vec<Var>,
    next_label: LabelId,
    /// The statement being analysed.
    at: *const Stmt,

    unique: Option<FuncId>,

    // State of a batch.
    g: Graph,
    vars: HashMap<VarId, VarInfo>,
    /// What is assigned to variables of func types, if all of it is functions and other
    /// variables. Oracle: ir.ReassignOracle.
    assigned: HashMap<VarId, Option<Vec<Source>>>,
    /// Variables that always have the same constant value.
    constants: HashMap<VarId, Expr>,
    /// What the variables that hold pointers can hold, if all of it is known.
    pointers: HashMap<VarId, Option<Vec<Pointer>>>,
    /// Stores through pointers: the function, the pointer, and the location of the stored value.
    stores: Vec<(Vec<Pointer>, LocId)>,
    /// The memory that parameters point to.
    contents: HashMap<VarId, LocId>,
    /// Locations of the allocations, by function and `Storage::Site`.
    sites: Vec<(FuncId, Vec<LocId>)>,
    /// For each append, by the same numbers: the array for more elements than there was room for. It is on the heap,
    /// but may hold addresses in the frame if nothing outlives that: the collector passes over them.
    grown: HashMap<(FuncId, u32), LocId>,

    log: Option<&'a mut Vec<Decision>>,

    /// Whether stores through pointers are followed.
    track: bool,

    // State of a function.
    func: FuncId,
    depth: i32,
    /// Labels with jumps back to them.
    looping: Vec<LabelId>,
}

impl Funcs for Analysis<'_> {
    fn outer(&self, f: FuncId) -> Option<FuncId> {
        self.funcs[f as usize].outer
    }
    fn results(&self, f: FuncId) -> Vec<LocId> {
        let r = &self.funcs[f as usize].results;
        r.iter().filter_map(|v| self.vars.get(v)).map(|v| v.loc).collect()
    }
}

/// Lets `string(b)` use the memory of `b`, for a string that is not needed for longer than the
/// operation it is an operand of. Oracle: cmd/compile/internal/walk/order.go.
fn share(e: &mut Expr, types: &Types) {
    match &mut e.kind {
        ExprKind::Convert(x) if types.is_string(e.ty) && is_bytes(types, x.ty) => e.mem = Storage::Shared,
        ExprKind::Aggregate(v) => v.iter_mut().for_each(|x| share(&mut x.1, types)),
        _ => {}
    }
}

/// Numbers the allocations of a function. `unique` is unique.Make for strings.
fn number(body: &mut [Stmt], types: &Types, unique: Option<FuncId>) -> u32 {
    fn expr(e: &mut Expr, n: &mut u32, types: &Types) {
        use ExprKind::*;
        if matches!(e.kind, Closure(_) | Concat(_) | Convert(_) | ToIface(_) | New(_) | SliceLit(..)) && e.mem != Storage::Shared {
            e.mem = Storage::Site(*n);
            *n += 1;
        }
        match &mut e.kind {
            Compare(_, x, y) => {
                share(x, types);
                share(y, types);
            }
            // Without a constant part the result could be the operand itself.
            Concat(v) if v.iter().any(|x| matches!(&x.kind, Str(s) if !s.is_empty())) => v.iter_mut().for_each(|x| share(x, types)),
            _ => {}
        }
        e.children_mut(&mut |x| expr(x, n, types));
    }
    let mut n = 0;
    walk_mut(body, &mut |s| {
        if let Stmt::Call { callee: Callee::Static(f), args, .. } = s {
            // It makes copies of strings itself (ssa/_gen/generic.rules).
            if Some(*f) == unique {
                args.iter_mut().for_each(|x| share(x, types));
            }
        }
        if let Stmt::MapGet { key, .. } | Stmt::MapDelete { key, .. } = s {
            share(key, types);
        }
        if let Some(m) = s.mem_mut() {
            *m = Storage::Site(n);
            n += 1;
        }
        s.exprs_mut(&mut |e| expr(e, &mut n, types));
    });
    n
}

impl Analysis<'_> {
    /// Analyses functions that call each other.
    fn batch(&mut self, list: &[FuncId], heap: &mut Vec<VarId>) {
        // More than this in one graph would take too long with the stores through pointers.
        const MAX: usize = 32;
        if list.len() <= MAX {
            return self.solve(list, true, Some(heap));
        }
        // Summaries from all together, which are then made better, function by function.
        self.solve(list, false, None);
        let mut groups: Vec<(FuncId, Vec<FuncId>)> = vec![];
        let mut of: HashMap<FuncId, usize> = HashMap::default();
        for f in list {
            let mut top = *f;
            while let Some(o) = self.funcs[top as usize].outer {
                top = o;
            }
            let i = *of.entry(top).or_insert_with(|| {
                groups.push((top, vec![]));
                groups.len() - 1
            });
            groups[i].1.push(*f);
        }
        for (_, g) in &groups {
            self.solve(g, true, None);
        }
        for (_, g) in &groups {
            self.solve(g, true, Some(heap));
        }
    }
    /// Solves the graph of some functions. Their bodies get the decisions if there is a list for variables on the
    /// heap. Without `stores`, all that is stored through pointers goes to the heap, as in the oracle.
    fn solve(&mut self, list: &[FuncId], stores: bool, heap: Option<&mut Vec<VarId>>) {
        self.track = stores;
        list.iter().for_each(|f| self.done[*f as usize] = false);
        self.g = Graph::new();
        self.vars.clear();
        self.assigned.clear();
        self.constants.clear();
        self.pointers.clear();
        self.stores.clear();
        self.contents.clear();
        self.grown.clear();
        self.calls.clear();
        self.sites.clear();
        let mut bodies = vec![];
        for f in list {
            let mut body = std::mem::take(&mut self.funcs[*f as usize].body);
            let n = number(&mut body, &self.p.types, self.unique);
            self.sites.push((*f, vec![BLANK; n as usize]));
            self.signature(*f);
            self.find_assigned(&body);
            self.find_pointers(*f, &body);
            bodies.push(body);
        }
        for (i, f) in list.iter().enumerate() {
            (self.func, self.depth) = (*f, 1);
            self.find_looping(&bodies[i]);
            self.stmts(&bodies[i]);
        }
        self.resolve_stores();
        for v in self.vars.values() {
            // A use outside of the loop that declares the variable extends its life.
            let depth = match (v.declared, v.used) {
                (Some(d), Some(u)) => d.min(u),
                (d, u) => d.or(u).unwrap_or(1),
            };
            self.g.locs[v.loc as usize].depth = depth;
        }
        let mut g = std::mem::replace(&mut self.g, Graph::new());
        // Too large for a frame? Parameters are there anyway.
        let mut vars: Vec<_> = self.vars.iter().map(|(v, i)| (*v, i.loc)).collect();
        vars.sort();
        for (v, l) in &vars {
            let x = &self.p.vars[*v as usize];
            let loc = &g.locs[*l as usize];
            let large = !loc.param && loc.result.is_none() && self.p.types.size_align(x.ty).0 > MAX_VAR;
            if x.by_ref() && (large || self.p.collecting.contains(&x.owner)) {
                g.flow(Hole::to(HEAP).addr(), *l);
            }
        }
        for (_, sites) in self.sites.iter().filter(|s| self.p.collecting.contains(&s.0)) {
            for l in sites.iter().filter(|l| **l != BLANK) {
                g.flow(Hole::to(HEAP).addr(), *l);
            }
        }
        let unsolved = (heap.is_some() && stores).then(|| g.clone());
        g.solve(self);

        let apply = heap.is_some();
        if let Some(g) = unsolved {
            self.vary(list, &bodies[0], g);
        }
        if let Some(heap) = heap {
            heap.extend(vars.iter().filter(|(v, l)| g.has(*l, ESCAPES) && self.p.vars[*v as usize].by_ref()).map(|v| v.0));
        }
        for (i, f) in list.iter().enumerate() {
            if apply {
                let calls = self.own_calls(&bodies[i], &g);
                self.decide(&mut bodies[i], &self.sites[i].1, &g, &HashMap::default());
                let mut calls = calls.into_iter();
                walk_mut(&mut bodies[i], &mut |s| {
                    if let Stmt::Call { callee, args, .. } = s {
                        if let Some(v) = calls.next().unwrap() {
                            variant::redirect(callee, args, v, Storage::Stack);
                        }
                    }
                });
            }
            self.leaks[*f as usize] = self.funcs[*f as usize].params.iter().map(|v| {
                let mut l = g.locs[self.vars[v].loc as usize].leaks;
                l.optimize();
                l
            }).collect();
        }
        if apply && self.log.is_some() {
            self.report(list, &bodies, &vars, &g);
        }
        for (f, body) in list.iter().zip(bodies) {
            let func = &mut self.funcs[*f as usize];
            func.body = body;
            if func.external {
                let mut l = Leaks::default();
                if func.noescape {
                    l.add(MUTATOR as usize, 0);
                    l.add(CALLEE as usize, 0);
                } else {
                    l.add(HEAP as usize, 0);
                }
                self.leaks[*f as usize] = vec![l; func.params.len()];
            }
            self.done[*f as usize] = true;
        }
    }

    /// Sets where the memory of the allocations in a body comes from. `places` are those in memory of the caller.
    fn decide(&self, body: &mut [Stmt], sites: &[LocId], g: &Graph, places: &HashMap<u32, u64>) {
        let set = |m: &mut Storage, conversion: bool| {
            let Storage::Site(n) = *m else { return };
            let l = sites[n as usize];
            *m = match places.get(&n) {
                _ if l == BLANK => Storage::Heap,
                _ if conversion && !g.has(l, MUTATES) => Storage::Shared,
                Some(off) => Storage::Caller(*off),
                _ if g.has(l, ESCAPES | RETURNED) => Storage::Heap,
                _ => Storage::Stack,
            };
        };
        fn expr(e: &mut Expr, types: &Types, constants: &HashMap<VarId, Expr>, set: &dyn Fn(&mut Storage, bool)) {
            let to_bytes = matches!(&e.kind, ExprKind::Convert(x) if types.is_string(x.ty) && is_bytes(types, e.ty));
            // What nothing modifies can be read-only data.
            let literal = matches!(&e.kind, ExprKind::SliceLit(_, v) if !v.is_empty() && v.iter().all(|x| x.1.data().is_some()));
            set(&mut e.mem, to_bytes || literal);
            if let ExprKind::ToIface(x) = &mut e.kind {
                // Constants need no memory of their own in interfaces.
                if let ExprKind::Var(v) = x.kind {
                    if let Some(c) = constants.get(&v) {
                        x.kind = c.kind.clone();
                    }
                }
            }
            e.children_mut(&mut |x| expr(x, types, constants, set));
        }
        walk_mut(body, &mut |s| {
            if let Some(m) = s.mem_mut() {
                set(m, false);
            }
            if let Stmt::Call { callee, .. } = s {
                if let Callee::Value(e) = callee {
                    if let [f] = self.callees(e)[..] {
                        *callee = Callee::Known(f, std::mem::replace(e, Expr::bool(false)));
                    }
                }
            }
            if let Stmt::MakeSlice { cap, mem: Storage::Stack | Storage::Caller(_), .. } = s {
                if let Some(n) = constant(cap, &self.constants) {
                    *cap = Expr::int(cap.ty, n);
                }
            }
            s.exprs_mut(&mut |e| expr(e, &self.p.types, &self.constants, &set));
        });
    }

    fn report(&mut self, list: &[FuncId], bodies: &[Vec<Stmt>], vars: &[(VarId, LocId)], g: &Graph) {
        let mut out = vec![];
        for (f, body) in list.iter().zip(bodies) {
            let func = &self.funcs[*f as usize];
            if func.pos == 0 || func.wrapper || func.external {
                continue;
            }
            for (v, l) in func.params.iter().zip(&self.leaks[*f as usize]) {
                let x = &self.p.vars[*v as usize];
                if !x.name.is_empty() && x.name != "_" && self.p.types.has_pointers(x.ty) {
                    let leaks = match (l.get(HEAP as usize), (0..RESULTS).filter_map(|i| Some((i, l.result(i)?))).collect::<Vec<_>>()) {
                        (Some(0), _) => "heap".into(),
                        (Some(_), _) => "content".into(),
                        (None, r) if r.is_empty() => "none".into(),
                        (None, r) => format!("results {r:?}"),
                    };
                    out.push(Decision { pos: func.pos, what: format!("param {} {leaks}", x.name) });
                }
            }
            for (v, l) in vars {
                let x = &self.p.vars[*v as usize];
                if x.owner == *f && x.by_ref() && g.has(*l, ESCAPES) {
                    out.push(Decision { pos: func.pos, what: format!("moved {}", x.name) });
                }
            }
            let mut at = func.pos;
            fn expr(e: &Expr, at: u32, p: &Program, out: &mut Vec<Decision>) {
                let at = if e.pos != 0 { e.pos } else { at };
                let kind = match &e.kind {
                    ExprKind::Closure(_) => "func",
                    ExprKind::Concat(_) => "concat",
                    ExprKind::New(_) => "new",
                    ExprKind::SliceLit(..) => "slice",
                    ExprKind::ToIface(x) if !p.types.is_interface(x.ty) && !p.types.is_direct(x.ty) => "iface",
                    ExprKind::Convert(x) if p.types.is_string(x.ty) != p.types.is_string(e.ty) => "convert",
                    _ => "",
                };
                if !kind.is_empty() {
                    out.push(Decision { pos: at, what: format!("{kind} {:?}", e.mem) });
                }
                e.children(&mut |x| expr(x, at, p, out));
            }
            walk(body, &mut |s| {
                let (kind, mem) = match s {
                    Stmt::At(pos) => {
                        at = *pos;
                        return;
                    }
                    Stmt::MakeSlice { mem, .. } => ("make", *mem),
                    Stmt::MakeMap { mem, .. } => ("make", *mem),
                    Stmt::Append { mem, .. } => ("append", *mem),
                    _ => ("", Storage::Heap),
                };
                if !kind.is_empty() {
                    out.push(Decision { pos: at, what: format!("{kind} {mem:?}") });
                }
                s.exprs(&mut |e| expr(e, at, self.p, &mut out));
            });
        }
        self.log.as_mut().unwrap().extend(out);
    }

    fn signature(&mut self, f: FuncId) {
        let func = &self.funcs[f as usize];
        // What callers do not know of gets no summary of this kind.
        for (i, v) in func.params.iter().enumerate().take(CONTENTS) {
            if matches!(self.p.types.ukind(self.p.vars[*v as usize].ty), Kind::Pointer(_) | Kind::Slice(_)) && func.outer.is_none() {
                let l = self.g.add(f, 1);
                self.g.locs[l as usize].content = Some(i);
                self.contents.insert(*v, l);
            }
        }
        for (v, result) in func.params.iter().map(|v| (*v, None)).chain(func.results.iter().enumerate().map(|(i, v)| (*v, Some(i)))) {
            let l = self.g.add(f, 1);
            self.g.locs[l as usize].param = result.is_none();
            self.g.locs[l as usize].result = result;
            self.vars.insert(v, VarInfo { loc: l, used: Some(1), ..VarInfo::default() });
            if let Some(c) = self.contents.get(&v) {
                self.g.flow(Hole::to(l).addr(), *c);
            }
            self.assigned.insert(v, None);
        }
    }

    // ---- facts about variables

    /// Notes which functions and constants variables hold.
    fn find_assigned(&mut self, body: &[Stmt]) {
        let p = self.p;
        let is_func = |v: VarId| matches!(p.types.ukind(p.vars[v as usize].ty), Kind::Func(_));
        walk(body, &mut |s| {
            let (v, e) = match s {
                Stmt::Declare(v, e) => (*v, e),
                Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), e) => (*v, e),
                _ => return s.dsts(&mut |v| {
                    if is_func(v) {
                        self.assigned.insert(v, None);
                    }
                }),
            };
            let x = &p.vars[v as usize];
            if matches!(s, Stmt::Declare(..)) && !x.reassigned && !x.addr_taken {
                let value = match &e.kind {
                    ExprKind::Var(u) => self.constants.get(u).cloned(),
                    _ => e.is_const().then(|| e.clone()),
                };
                if let Some(c) = value {
                    self.constants.insert(v, c);
                }
            }
            if is_func(v) {
                let list = self.assigned.entry(v).or_insert_with(|| Some(vec![]));
                match (&e.kind, &mut *list) {
                    (ExprKind::Zero, _) => {} // a call panics
                    (ExprKind::Func(f) | ExprKind::Closure(f), Some(list)) => list.push(Source::Func(*f)),
                    (ExprKind::Var(x), Some(list)) => list.push(Source::Var(*x)),
                    _ => *list = None,
                }
            }
        });
    }
    /// The functions that a func value can be; empty if not known.
    fn callees(&self, e: &Expr) -> Vec<FuncId> {
        let mut out = vec![];
        let known = match &e.kind {
            ExprKind::Func(f) | ExprKind::Closure(f) => {
                out.push(*f);
                true
            }
            ExprKind::Var(v) => self.held(*v, &mut out, &mut vec![]),
            _ => false,
        };
        if known { out } else { vec![] }
    }
    /// Adds the functions that a variable can hold; returns false if not all are known.
    fn held(&self, v: VarId, out: &mut Vec<FuncId>, seen: &mut Vec<VarId>) -> bool {
        if seen.contains(&v) {
            return true;
        }
        seen.push(v);
        if self.p.vars[v as usize].addr_taken {
            return false;
        }
        let Some(Some(list)) = self.assigned.get(&v) else { return false };
        list.iter().all(|s| match s {
            Source::Func(f) => {
                if !out.contains(f) {
                    out.push(*f);
                }
                true
            }
            Source::Var(v) => self.held(*v, out, seen),
        })
    }
    /// Notes what variables hold that are used as pointers.
    fn find_pointers(&mut self, f: FuncId, body: &[Stmt]) {
        for v in self.funcs[f as usize].params.iter().chain(&self.funcs[f as usize].results) {
            self.pointers.insert(*v, None);
        }
        let p = self.p;
        walk(body, &mut |s| {
            let mut add = |v: VarId, list: Option<Vec<Pointer>>| {
                let old = self.pointers.entry(v).or_insert_with(|| Some(vec![]));
                match (&mut *old, list) {
                    (Some(old), Some(list)) => list.into_iter().for_each(|x| if !old.contains(&x) { old.push(x) }),
                    _ => *old = None,
                }
            };
            match s {
                Stmt::Declare(v, e) | Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), e) => add(*v, pointees(e, f, &p.types)),
                Stmt::MakeSlice { dst, mem: Storage::Site(n), .. } => add(*dst, Some(vec![Pointer::Site(f, *n)])),
                Stmt::Append { dst, slice, mem: Storage::Site(n), .. } => {
                    let list = pointees(slice, f, &p.types).map(|mut l| {
                        l.extend([Pointer::Site(f, *n), Pointer::Grown(f, *n)]);
                        l
                    });
                    add(*dst, list)
                }
                // A part of the variable, which can hold pointers only as a whole.
                _ => s.dsts(&mut |v| add(v, None)),
            }
        });
    }
    /// The locations that pointers can lead to; `None` if there are others.
    fn lead(&self, list: &[Pointer], out: &mut Vec<LocId>, seen: &mut Vec<VarId>) -> bool {
        list.iter().all(|x| {
            let loc = match x {
                Pointer::Addr(v) => match self.vars.get(v) {
                    Some(i) => i.loc,
                    None => return false,
                },
                Pointer::Site(f, n) => self.sites.iter().find(|s| s.0 == *f).unwrap().1[*n as usize],
                Pointer::Grown(f, n) => match self.grown.get(&(*f, *n)) {
                    Some(l) => *l,
                    None => return false,
                },
                Pointer::Var(v) => {
                    if seen.contains(v) {
                        return true;
                    }
                    seen.push(*v);
                    let x = &self.p.vars[*v as usize];
                    if let (Some(l), false, false) = (self.contents.get(v), x.reassigned, x.addr_taken) {
                        out.push(*l);
                        return true;
                    }
                    let Some(Some(list)) = self.pointers.get(v) else { return false };
                    return !x.addr_taken && !(x.captured && x.changed) && self.lead(list, out, seen);
                }
            };
            // Unreachable code has no locations.
            loc == BLANK || {
                out.push(loc);
                true
            }
        })
    }
    /// The hole for what is stored through a pointer.
    fn store(&mut self, pointer: &Expr) -> Hole {
        if !self.track {
            return Hole::to(HEAP);
        }
        let Some(list) = pointees(pointer, self.func, &self.p.types) else { return Hole::to(HEAP) };
        let l = self.g.add(self.func, self.depth);
        self.stores.push((list, l));
        Hole::to(l)
    }
    /// Connects the stores with what their pointers lead to.
    fn resolve_stores(&mut self) {
        for (list, value) in std::mem::take(&mut self.stores) {
            let mut to = vec![];
            if self.lead(&list, &mut to, &mut vec![]) {
                to.iter().for_each(|l| self.g.flow(Hole::to(*l), value));
            } else {
                self.g.flow(Hole::to(HEAP), value);
            }
        }
    }
    fn find_looping(&mut self, body: &[Stmt]) {
        let (mut seen, mut looping) = (vec![], vec![]);
        walk(body, &mut |s| match s {
            Stmt::Label(l) => seen.push(*l),
            Stmt::Goto(l) if seen.contains(l) && !looping.contains(l) => looping.push(*l),
            _ => {}
        });
        self.looping = looping;
    }

    /// The location of a variable that is used here.
    fn var(&mut self, v: VarId) -> LocId {
        let (owner, depth) = (self.p.vars[v as usize].owner, self.depth);
        let here = owner == self.func;
        let g = &mut self.g;
        let i = self.vars.entry(v).or_insert_with(|| VarInfo { loc: g.add(owner, 1), ..VarInfo::default() });
        if here {
            i.used = Some(i.used.map_or(depth, |d| d.min(depth)));
        }
        i.loc
    }
    fn used(&mut self, v: VarId) {
        self.var(v);
    }
    fn declare(&mut self, v: VarId, e: &Expr) {
        let (func, depth) = (self.func, self.depth);
        let g = &mut self.g;
        let i = self.vars.entry(v).or_insert_with(|| VarInfo { loc: g.add(func, 1), ..VarInfo::default() });
        let loc = i.loc;
        match i.declared {
            None => i.declared = Some(depth),
            Some(d) => {
                // A loop makes a new variable for each iteration, with the old value. gc
                // rewrites the loop to carry it in another variable (loopvar package).
                i.declared = Some(d.max(depth));
                let c = *i.carried.get_or_insert_with(|| g.add(func, d));
                g.flow(Hole::to(loc), c);
                if matches!(e.kind, ExprKind::Var(x) if x == v) {
                    return g.flow(Hole::to(c), loc);
                }
                return self.expr(Hole::to(c), e);
            }
        }
        self.expr(Hole::to(loc), e);
    }

    // ---- statements. Oracle: stmt.go, assign.go and call.go.

    fn stmts(&mut self, list: &[Stmt]) {
        let depth = self.depth;
        for s in list {
            self.stmt(s);
        }
        self.depth = depth;
    }

    fn dst(&mut self, v: &Option<VarId>) -> Hole {
        Hole::to(v.map_or(BLANK, |v| self.var(v)))
    }

    fn stmt(&mut self, s: &Stmt) {
        self.at = s;
        match s {
            Stmt::Declare(v, e) => self.declare(*v, e),
            Stmt::Assign(None, e) => self.discard(e),
            Stmt::Assign(Some(place), e) => {
                let k = self.place(place);
                if self.is_header_data(place) {
                    return self.unsafe_value(Hole::to(HEAP), e);
                }
                self.expr(if is_self_assign(place, e, &self.p.types) { Hole::to(BLANK) } else { k }, e)
            }
            Stmt::Call { dsts, callee, args, link } => self.call(dsts, callee, args, *link),
            Stmt::Loop { body, post, .. } => {
                self.depth += 1;
                self.stmts(body);
                self.stmts(post);
                self.depth -= 1;
            }
            Stmt::Label(l) if self.looping.contains(l) => self.depth += 1,
            Stmt::Defer { frame, closure, mem, .. } => {
                // The memory is needed until the function returns, and once only.
                let once = self.depth == 1 && self.p.vars[*frame as usize].owner == self.func;
                let l = self.g.add(self.func, 1);
                self.set_site(*mem, l);
                if !once {
                    self.g.flow(Hole::to(HEAP).addr(), l);
                }
                self.expr(Hole::to(if once { BLANK } else { HEAP }), closure);
            }
            Stmt::Go(e) | Stmt::Panic(e) => self.expr(Hole::to(HEAP), e),
            Stmt::Send(c, v) => {
                self.discard(c);
                self.expr(Hole::to(HEAP), v);
            }
            Stmt::Select { cases, .. } => {
                for c in cases {
                    self.discard(&c.chan);
                    c.send.iter().for_each(|v| self.expr(Hole::to(HEAP), v));
                }
                s.dsts(&mut |v| self.used(v));
            }
            Stmt::TypeAssert { dst, x, .. } => {
                let k = self.dst(dst);
                self.unpack(k, x, dst.map(|d| self.p.vars[d as usize].ty));
                s.dsts(&mut |v| self.used(v));
            }
            Stmt::MakeSlice { dst, len, cap, mem } => {
                self.discard(len);
                self.discard(cap);
                let k = self.dst(&Some(*dst));
                let l = self.spill(k, *mem);
                let elem = self.p.types.size_align(self.p.types.elem(self.p.vars[*dst as usize].ty)).0;
                let large = self.constant(cap).is_some_and(|n| n < 0 || n as u64 > MAX_IMPLICIT / elem.max(1));
                if elem == 0 || large {
                    self.g.flow(Hole::to(HEAP).addr(), l);
                }
            }
            Stmt::MakeMap { dst, hint, mem } => {
                hint.iter().for_each(|e| self.discard(e));
                let k = self.dst(&Some(*dst));
                self.spill(k, *mem);
            }
            Stmt::MapSet { map, key, value } => {
                self.discard(map);
                self.expr(Hole::to(HEAP), key);
                self.expr(Hole::to(HEAP), value);
            }
            Stmt::MapSlot { dst, map, key } => {
                self.used(*dst);
                self.discard(map);
                self.expr(Hole::to(HEAP), key);
            }
            Stmt::MapIterInit { it, map } => {
                let k = self.dst(&Some(*it));
                self.expr(k, map);
            }
            Stmt::Clear(x) => self.expr(Hole::to(MUTATOR), x),
            Stmt::Extend { dst, slice, by } => {
                let k = self.dst(&Some(*dst));
                self.appendee(k, slice);
                self.discard(by);
            }
            Stmt::Append { dst, slice, elems, spread, mem } => {
                let k = self.dst(&Some(*dst));
                let pointers = self.p.types.has_pointers(self.p.types.elem(slice.ty));
                let into = if pointers {
                    // Elements go to the old array or a new one, which gets the old elements, too.
                    let grown = self.g.add(self.func, 1);
                    if let Storage::Site(n) = *mem {
                        self.grown.insert((self.func, n), grown);
                    }
                    self.g.flow(k.addr(), grown);
                    let to = self.tee(&[k, Hole::to(MUTATOR), Hole::to(grown).deref()]);
                    self.expr(to, slice);
                    let old = self.store(slice);
                    self.tee(&[old, Hole::to(grown)])
                } else {
                    self.appendee(k, slice);
                    Hole::to(BLANK)
                };
                elems.iter().for_each(|e| self.expr(into, e));
                if let Some(x) = spread {
                    self.expr(if pointers { into.deref() } else { into }, x);
                }
                // The frame's array is used only once, so loops do not matter.
                let l = self.spill(k, *mem);
                self.g.locs[l as usize].depth = 0;
            }
            Stmt::Copy { to, from, .. } => {
                self.expr(Hole::to(MUTATOR), to);
                let pointers = self.p.types.has_pointers(self.p.types.elem(to.ty));
                let k = if pointers { self.store(to).deref() } else { Hole::to(BLANK) };
                self.expr(k, from);
                s.dsts(&mut |v| self.used(v));
            }
            _ => {
                s.exprs(&mut |e| self.discard(e));
                s.dsts(&mut |v| self.used(v));
                s.blocks(&mut |b| self.stmts(b));
            }
        }
    }

    /// A slice that something is appended to. Returns whether its elements have pointers.
    fn appendee(&mut self, k: Hole, slice: &Expr) -> bool {
        let pointers = self.p.types.has_pointers(self.p.types.elem(slice.ty));
        // The array may be used further, or its elements copied to a new one.
        let mut to = vec![k, Hole::to(MUTATOR)];
        if pointers {
            to.push(Hole::to(HEAP).deref());
        }
        let to = self.tee(&to);
        self.expr(to, slice);
        pointers
    }

    fn call(&mut self, dsts: &[Option<VarId>], callee: &Callee, args: &[Expr], link: Link) {
        let ks: Vec<_> = dsts.iter().map(|d| self.dst(d)).collect();
        let callees = match callee {
            Callee::Static(f) => vec![*f],
            Callee::Value(e) | Callee::Known(_, e) => {
                let list = self.callees(e);
                let known = !list.is_empty() || ks.iter().all(|k| k.dst == BLANK);
                self.expr(Hole::to(if known { BLANK } else { CALLEE }), e);
                list
            }
            Callee::Method(x, i) => {
                let list = self.p.targets.get(&(self.p.types.under(x.ty), *i)).filter(|l| l.iter().all(|f| self.done[*f as usize]));
                if let (Some(list), true) = (list, link == Link::Known) {
                    return self.method(&ks, x, &list.clone(), args);
                }
                self.expr(Hole::to(HEAP), x);
                vec![]
            }
        };
        if link != Link::Known || callees.is_empty() {
            // Results come from the heap, then.
            let escapes = link != Link::NoEscape;
            for a in args {
                let k = if escapes { Hole::to(HEAP) } else { self.tee(&[Hole::to(MUTATOR), Hole::to(CALLEE)]) };
                self.expr(k, a);
            }
            return;
        }
        for f in callees.iter().filter(|f| !self.done[**f as usize]).copied().collect::<Vec<_>>() {
            let results = self.funcs[f as usize].results.clone();
            for (k, r) in ks.iter().zip(results) {
                let l = self.vars[&r].loc;
                self.g.flow(*k, l);
            }
            // What it stores through its parameters is in our objects then.
            for (a, v) in args.iter().zip(self.funcs[f as usize].params.clone()) {
                if let Some(c) = self.contents.get(&v).copied() {
                    let k = self.store(a);
                    self.g.flow(k, c);
                }
            }
        }
        let mut buffer = BLANK;
        if let [f] = callees[..] {
            let variant = self.variants.get(&f).filter(|_| link == Link::Known && self.done[f as usize] && self.track);
            if let Some(v) = variant {
                buffer = self.g.add(self.func, self.depth);
                if v.nested {
                    self.g.flow(Hole::to(buffer).addr(), buffer);
                }
                self.calls.push(variant::Call { at: self.at, callee: f, loc: buffer });
                if self.p.collecting.contains(&self.func) {
                    self.g.flow(Hole::to(HEAP).addr(), buffer);
                }
                for (k, r) in ks.iter().zip(&self.funcs[f as usize].results) {
                    if self.p.types.has_pointers(self.p.vars[*r as usize].ty) && k.dst != BLANK {
                        self.g.flow(k.addr(), buffer);
                    }
                }
            }
        }
        let escape = callees.iter().any(|f| self.funcs[*f as usize].symbol.starts_with("internal/abi.EscapeNonString["));
        let uintptrs = callees.iter().any(|f| self.funcs[*f as usize].uintptr_escapes);
        for (i, a) in args.iter().enumerate() {
            if escape {
                let k = if self.non_string_pointers(a.ty) { HEAP } else { BLANK };
                self.expr(Hole::to(k), a);
                continue;
            }
            if uintptrs {
                self.escaping_uintptrs(a);
            }
            let mut to = vec![];
            for f in &callees {
                self.argument(*f, i, &ks, args, 0, buffer, &mut to);
            }
            let k = self.tee(&to);
            self.expr(k, a);
        }
    }
    /// A call of an interface method, which can only be one of `list`. Their first parameter is the data word
    /// of the receiver. What flows to their results, or else comes from the heap, is in the summaries.
    fn method(&mut self, ks: &[Hole], x: &Expr, list: &[FuncId], args: &[Expr]) {
        for (i, a) in std::iter::once(x).chain(args).enumerate() {
            let mut to = vec![];
            if list.iter().any(|f| self.funcs[*f as usize].uintptr_escapes) {
                self.escaping_uintptrs(a);
            }
            for f in list {
                self.argument(*f, i, ks, args, 1, BLANK, &mut to);
            }
            let k = self.tee(&to);
            self.expr(k, a);
        }
    }
    /// Where argument `i` of a call of `f` goes. Oracle: tagHole. `args` are the arguments from number `first`.
    fn argument(&mut self, f: FuncId, i: usize, ks: &[Hole], args: &[Expr], first: usize, buffer: LocId, to: &mut Vec<Hole>) {
        if !self.done[f as usize] {
            let v = self.funcs[f as usize].params[i];
            return to.push(Hole::to(self.vars[&v].loc));
        }
        // A declaration of an external function can have fewer parameters.
        let leaks = if buffer == BLANK { &self.leaks } else { &self.returns };
        let Some(l) = leaks[f as usize].get(i).copied() else { return to.push(Hole::to(HEAP)) };
        to.extend(l.get(BUFFER).map(|n| Hole::to(buffer).shift(n)));
        for sink in [HEAP, MUTATOR, CALLEE] {
            to.extend(l.get(sink as usize).map(|n| Hole::to(sink).shift(n)));
        }
        for (r, k) in ks.iter().enumerate() {
            to.extend(l.result(r).map(|n| k.shift(n)));
        }
        for j in 0..CONTENTS {
            if let Some(n) = l.content(j) {
                let k = match j.checked_sub(first).and_then(|j| args.get(j)) {
                    Some(a) => self.store(a),
                    None => Hole::to(HEAP), // the data word of an interface
                };
                to.push(k.shift(n));
            }
        }
    }
    /// Pointers converted to uintptr among the arguments of a `//go:uintptrescapes` function.
    fn escaping_uintptrs(&mut self, a: &Expr) {
        match &a.kind {
            ExprKind::SliceLit(_, v) => v.iter().for_each(|x| self.escaping_uintptrs(&x.1)),
            // The lowering has put it in a variable.
            ExprKind::Convert(x) if matches!(x.kind, ExprKind::Var(_)) => self.expr(Hole { dst: HEAP, derefs: 0 }, x),
            _ => {}
        }
    }
    fn non_string_pointers(&self, t: Ty) -> bool {
        match self.p.types.ukind(t) {
            Kind::Basic(Basic::String) => false,
            Kind::Struct(f) => f.iter().any(|f| self.non_string_pointers(f.ty)),
            Kind::Array(_, e) => self.non_string_pointers(*e),
            _ => self.p.types.has_pointers(t),
        }
    }
    /// The value of an integer expression, also if a variable holds it that never changes.
    fn constant(&self, e: &Expr) -> Option<i64> {
        constant(e, &self.constants)
    }

    /// A hole that flows to all of `ks`.
    fn tee(&mut self, ks: &[Hole]) -> Hole {
        match ks {
            [] => Hole::to(BLANK),
            [k] => *k,
            _ => {
                let l = self.g.add(self.func, self.depth);
                ks.iter().for_each(|k| self.g.flow(*k, l));
                Hole::to(l)
            }
        }
    }
    fn set_site(&mut self, m: Storage, l: LocId) {
        let Storage::Site(n) = m else { panic!("an allocation without number") };
        let f = self.func;
        self.sites.iter_mut().find(|s| s.0 == f).unwrap().1[n as usize] = l;
    }
    /// An allocation whose address flows to `k`.
    fn spill(&mut self, k: Hole, m: Storage) -> LocId {
        let l = self.g.add(self.func, self.depth);
        self.set_site(m, l);
        self.g.flow(k.addr(), l);
        l
    }

    // ---- expressions. Oracle: expr.go.

    fn discard(&mut self, e: &Expr) {
        self.expr(Hole::to(BLANK), e);
    }

    /// The hole for an assignment to a place.
    fn place(&mut self, e: &Expr) -> Hole {
        match &e.kind {
            ExprKind::Var(v) => Hole::to(self.var(*v)),
            ExprKind::Global(_) => Hole::to(HEAP),
            ExprKind::Field(x, _) => self.place(x),
            ExprKind::Deref(x) => {
                self.expr(Hole::to(MUTATOR), x);
                self.store(x)
            }
            ExprKind::Index(x, i) => {
                self.discard(i);
                if matches!(self.p.types.ukind(x.ty), Kind::Array(..)) {
                    return self.place(x);
                }
                self.expr(Hole::to(MUTATOR), x);
                self.store(x)
            }
            k => panic!("assignment to {k:?}"),
        }
    }

    fn expr(&mut self, mut k: Hole, e: &Expr) {
        if k.derefs >= 0 && !self.p.types.has_pointers(e.ty) {
            k = Hole::to(BLANK);
        }
        match &e.kind {
            ExprKind::Var(v) => {
                let l = self.var(*v);
                self.g.flow(k, l);
            }
            ExprKind::Addr(x) => self.expr(k.addr(), x),
            ExprKind::Deref(x) => self.expr(k.deref(), x),
            ExprKind::Field(x, _) => self.expr(k, x),
            ExprKind::Index(x, i) => {
                let array = matches!(self.p.types.ukind(x.ty), Kind::Array(..));
                self.expr(if array { k } else { k.deref() }, x);
                self.discard(i);
            }
            ExprKind::Slice(x, parts) => {
                self.expr(k, x);
                parts.iter().flatten().for_each(|x| self.discard(x));
            }
            ExprKind::Closure(f) => {
                let l = self.spill(k, e.mem);
                self.g.locs[l as usize].closure = Some(*f);
                let mut size = 8;
                for v in self.funcs[*f as usize].captures.clone() {
                    let x = &self.p.vars[v as usize];
                    size += if x.by_ref() { 8 } else { self.p.types.size_align(x.ty).0 };
                    let src = self.var(v);
                    self.g.flow(if x.by_ref() { Hole::to(l).addr() } else { Hole::to(l) }, src);
                }
                self.limit(l, size, MAX_IMPLICIT);
            }
            ExprKind::New(x) => {
                let l = self.spill(k, e.mem);
                self.limit(l, self.p.types.size_align(x.ty).0, MAX_IMPLICIT);
                self.expr(Hole::to(l), x);
            }
            ExprKind::SliceLit(n, v) => {
                let l = self.spill(k, e.mem);
                let size = self.p.types.size_align(self.p.types.elem(e.ty)).0;
                self.limit(l, size.saturating_mul(*n as u64), MAX_IMPLICIT);
                v.iter().for_each(|x| self.expr(Hole::to(l), &x.1));
            }
            ExprKind::Aggregate(v) => v.iter().for_each(|x| self.expr(k, &x.1)),
            ExprKind::Concat(v) => {
                self.spill(k, e.mem);
                v.iter().for_each(|x| self.discard(x));
            }
            ExprKind::ToIface(x) => {
                if self.p.types.is_interface(x.ty) || self.p.types.is_direct(x.ty) {
                    return self.expr(k, x);
                }
                let l = self.spill(k, e.mem);
                self.limit(l, self.p.types.size_align(x.ty).0, MAX_IFACE);
                self.expr(Hole::to(l), x);
            }
            ExprKind::Unpack(x) => self.unpack(k, x, Some(e.ty)),
            // Only a view of its operand, for an operation that does not keep it.
            ExprKind::Convert(x) if e.mem == Storage::Shared => self.discard(x),
            ExprKind::Convert(x) => {
                let types = &self.p.types;
                match (types.ukind(x.ty), types.ukind(e.ty)) {
                    (Kind::Basic(Basic::String), Kind::Slice(_)) | (Kind::Slice(_), Kind::Basic(_)) => {
                        self.spill(k, e.mem);
                        self.discard(x);
                    }
                    (Kind::Basic(b), Kind::Basic(Basic::String)) if *b != Basic::String => {
                        self.spill(k, e.mem);
                        self.discard(x);
                    }
                    (Kind::Basic(Basic::Uintptr), Kind::Basic(Basic::UnsafePointer)) => self.unsafe_value(k, x),
                    // System calls get addresses like this. gc does not see that they write to memory.
                    (Kind::Basic(Basic::UnsafePointer), Kind::Basic(Basic::Uintptr)) => {
                        let k = self.tee(&[k, Hole::to(MUTATOR)]);
                        self.expr(k, x);
                    }
                    (Kind::Slice(_), Kind::Array(..)) => self.expr(k.deref(), x),
                    _ => self.expr(k, x),
                }
            }
            ExprKind::MinMax { args, .. } => args.iter().for_each(|x| self.expr(k, x)),
            ExprKind::DataPtr(x) => self.expr(k, x),
            ExprKind::PtrAdd(x, n) | ExprKind::UnsafeSlice(x, n) | ExprKind::UnsafeString(x, n) => {
                self.expr(k, x);
                self.discard(n);
            }
            _ => e.children(&mut |x| self.discard(x)),
        }
    }
    fn limit(&mut self, l: LocId, size: u64, max: u64) {
        if size > max {
            self.g.flow(Hole::to(HEAP).addr(), l);
        }
    }
    /// The value of type `t` in an interface.
    fn unpack(&mut self, k: Hole, x: &Expr, t: Option<Ty>) {
        let boxed = t.is_some_and(|t| !self.p.types.is_interface(t) && !self.p.types.is_direct(t));
        let none = t.is_none_or(|t| !self.p.types.has_pointers(t));
        self.expr(if none { Hole::to(BLANK) } else if boxed { k.deref() } else { k }, x);
    }

    /// Looks for pointers in arithmetic on uintptr.
    fn unsafe_value(&mut self, k: Hole, e: &Expr) {
        match &e.kind {
            ExprKind::Convert(x) if self.p.types.basic(x.ty) == Some(Basic::UnsafePointer) => self.expr(k, x),
            ExprKind::Field(x, _) if self.is_header_data(e) => {
                let ExprKind::Deref(x) = &x.kind else { unreachable!() };
                self.expr(k.deref(), x);
            }
            ExprKind::Unary(_, x) => self.unsafe_value(k, x),
            ExprKind::Binary(BinOp::Shl | BinOp::Shr, x, y) => {
                self.unsafe_value(k, x);
                self.discard(y);
            }
            ExprKind::Binary(_, x, y) => {
                self.unsafe_value(k, x);
                self.unsafe_value(k, y);
            }
            _ => self.discard(e),
        }
    }
    /// The field Data of reflect.SliceHeader or StringHeader, by pointer.
    fn is_header_data(&self, e: &Expr) -> bool {
        let ExprKind::Field(x, 0) = &e.kind else { return false };
        matches!(x.kind, ExprKind::Deref(_))
            && self.p.types.as_named(x.ty).is_some_and(|n| matches!(&*n.name, "reflect.SliceHeader" | "reflect.StringHeader"))
    }
}

/// What a pointer, or a slice, can be; `None` if not known. Places inside of objects count as the whole.
fn pointees(e: &Expr, f: FuncId, types: &Types) -> Option<Vec<Pointer>> {
    // The object around a place.
    fn around(e: &Expr, f: FuncId, types: &Types) -> Option<Vec<Pointer>> {
        match &e.kind {
            ExprKind::Var(v) => Some(vec![Pointer::Addr(*v)]),
            ExprKind::Field(x, _) => around(x, f, types),
            ExprKind::Deref(x) => pointees(x, f, types),
            ExprKind::Index(x, _) if matches!(types.ukind(x.ty), Kind::Array(..)) => around(x, f, types),
            ExprKind::Index(x, _) => pointees(x, f, types),
            _ => None,
        }
    }
    match (&e.kind, e.mem) {
        (ExprKind::Zero, _) => Some(vec![]),
        (ExprKind::Var(v), _) => Some(vec![Pointer::Var(*v)]),
        (ExprKind::Addr(x), _) => around(x, f, types),
        (ExprKind::New(_) | ExprKind::SliceLit(..), Storage::Site(n)) => Some(vec![Pointer::Site(f, n)]),
        (ExprKind::Slice(x, _), _) => pointees(x, f, types),
        _ => None,
    }
}

fn constant(e: &Expr, constants: &HashMap<VarId, Expr>) -> Option<i64> {
    match &e.kind {
        ExprKind::Int(i) => i64::try_from(i).ok(),
        ExprKind::Var(v) => constant(constants.get(v)?, constants),
        _ => None,
    }
}

fn is_bytes(types: &Types, t: Ty) -> bool {
    matches!(types.ukind(t), Kind::Slice(e) if types.basic(*e) == Some(Basic::Uint8))
}

/// Does the assignment leave all lifetimes as they are, like `b.buf = b.buf[n:m]`?
/// Oracle: isSelfAssign in utils.go.
fn is_self_assign(dst: &Expr, src: &Expr, types: &Types) -> bool {
    // *v, or a field of it
    fn base(e: &Expr) -> Option<VarId> {
        let p = match &e.kind {
            ExprKind::Field(x, _) => x,
            _ => e,
        };
        match &p.kind {
            ExprKind::Deref(x) => match x.kind {
                ExprKind::Var(v) => Some(v),
                _ => None,
            },
            _ => None,
        }
    }
    if let ExprKind::Slice(x, _) = &src.kind {
        // Not for arrays, where this makes a new pointer.
        if types.elem_of_ptr(x.ty).is_none() && base(dst).is_some() && base(dst) == base(x) {
            return true;
        }
    }
    match (&dst.kind, &src.kind) {
        (ExprKind::Field(x, _), ExprKind::Field(y, _)) => same(x, y),
        (ExprKind::Index(x, i), ExprKind::Index(y, j)) => pure(i) && pure(j) && same(x, y),
        _ => false,
    }
}
/// Can the expression not change anything?
fn pure(e: &Expr) -> bool {
    use ExprKind::*;
    let mut ok = matches!(
        e.kind,
        Var(_) | Global(_) | Zero | Bool(_) | Int(_) | Float(_) | Complex(..) | Str(_) | Binary(..) | Unary(..) | Index(..) | Convert(_) | Len(_) | Cap(_) | Field(..) | Deref(_)
    );
    e.children(&mut |x| ok &= pure(x));
    ok
}
/// Do both expressions denote the same? Oracle: ir.SameSafeExpr.
fn same(a: &Expr, b: &Expr) -> bool {
    use ExprKind::*;
    match (&a.kind, &b.kind) {
        (Var(x), Var(y)) => x == y,
        (Global(x), Global(y)) => x == y,
        (Field(x, i), Field(y, j)) => i == j && same(x, y),
        (Deref(x), Deref(y)) => same(x, y),
        (Index(x, i), Index(y, j)) => same(x, y) && same(i, j),
        (Int(x), Int(y)) => x == y,
        _ => false,
    }
}
