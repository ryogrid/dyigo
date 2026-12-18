//! Inlining of small functions before the escape analysis, which then finds that what they
//! allocate for their callers can be on the stack. LLVM inlines the rest. Calls of interface
//! methods become static where the dynamic type is known.
//! Oracle: cmd/compile/internal/inline/inl.go and devirtualize/devirtualize.go.

mod bounds;
mod hoist;
mod devirt;

pub use bounds::split_loops;

use dyigo_tir::*;
use dyigo_tir::hash::{HashMap, HashSet};

/// More than twice that of gc, which keeps compile times short.
const MAX_COST: i32 = 200;
const CALL: i32 = 57;
/// Calling a parameter, which may become a known function.
const PARAM_CALL: i32 = 17;
/// Functions with so many nodes are big, and only the smallest ones are inlined into them.
const BIG: i32 = 5000;
const MAX_COST_IN_BIG: i32 = 20;
/// A bulky function (see `is_bulky`) that another one calls from more places is not inlined there.
const MAX_COPIES: u32 = 16;

/// Hot calls may cost more. Oracle: inlineHotMaxBudget.
const MAX_COST_HOT: i32 = 2000;

/// What a cold branch (see `Inliner::is_cold`) counts at most, if it costs at most `COLD_MAX_REAL` and has no loop
/// (design/o5/02-cold-paths.md). A function is inlinable only if its real cost is at most `2 * MAX_COST`.
const COLD_MAX: i32 = 16;
const COLD_MAX_REAL: i32 = 150;
/// Functions that never return, besides those whose bodies end in a panic.
const NORETURN: &[&str] = &["os.Exit", "runtime.Goexit", "log.Fatal", "log.Fatalf", "log.Fatalln"];

/// A profile of the program, and what finds the line of a position.
#[derive(Clone, Copy)]
pub struct Hints<'a> {
    pub profile: &'a dyigo_pgo::Profile,
    pub line: &'a dyn Fn(u32) -> i64,
}
impl<'a> Hints<'a> {
    /// The functions called at a position of `f`, which nothing has been inlined at, and the weights.
    fn called(&self, f: &Func, at: u32) -> &'a [(String, i64)] {
        if f.pos == 0 || !self.profile.calls.contains_key(&f.name) {
            return &[];
        }
        self.profile.called(&f.name, (self.line)(at) - (self.line)(f.pos))
    }
}

/// Inlines calls in all functions. Code generation implements the functions `known` itself.
/// Returns the functions that could be inlined, and their costs.
pub fn inline(p: &mut Program, known: &HashSet<String>, hints: Option<Hints>) -> Vec<(FuncId, i32)> {
    devirt::direct_calls(p, hints);
    let mut funcs = std::mem::take(&mut p.funcs);
    let cheap = |f: &Func| {
        let name = f.symbol.rsplit_once('.').map_or("", |n| n.1);
        let byte_order = f.package == "encoding/binary" && (f.symbol.contains(".littleEndian.") || f.symbol.contains(".bigEndian."));
        known.contains(&f.symbol)
            || f.symbol == "internal/abi.NoEscape"
            || f.symbol.starts_with("internal/abi.EscapeNonString[")
            || ((byte_order || f.package == "internal/byteorder") && name.contains("Uint"))
    };
    let calls = funcs.iter().map(|f| if cheap(f) { 0 } else if f.symbol == "runtime.throw" { 80 } else { CALL }).collect();
    let keeps = funcs.iter().map(|f| in_runtime(&f.package) && has_loop(&f.body)).collect();
    let noreturn = funcs.iter().map(|f| NORETURN.contains(&&*f.symbol)).collect();
    let n = funcs.len();
    let mut i = Inliner { p, funcs: vec![], costs: vec![None; n], full_costs: vec![None; n], real_costs: vec![None; n], discounted: vec![false; n], noreturn, hints, calls, bulky: vec![false; n], keeps, calls_here: HashMap::default(), at: 0, next_label: 0, passed: HashSet::default(), names: HashMap::default(), stats: (0, 0), closure_calls: HashSet::default(), closure_vars: HashMap::default(), expanded: HashSet::default() };
    let mut all = vec![];
    let order = components_for_inlining(&funcs);
    std::mem::swap(&mut i.funcs, &mut funcs);
    for c in order {
        // For a function and its closures together, since LLVM may put them together.
        i.calls_here.clear();
        for f in &c {
            walk(&i.funcs[*f as usize].body, &mut |s| match s {
                Stmt::Call { callee: Callee::Static(g), .. } if i.bulky[*g as usize] || i.discounted[*g as usize] => *i.calls_here.entry(*g).or_default() += 1,
                _ => {}
            });
        }
        for f in &c {
            i.function(*f);
        }
        for f in &c {
            let body = &i.funcs[*f as usize].body;
            let mut returns = false;
            walk(body, &mut |s| returns |= matches!(s, Stmt::Return));
            i.noreturn[*f as usize] |= !returns && i.ends_without_return(body);
        }
        // Closures are in the component of the function around them.
        let mut roots = c.iter().copied().filter(|f| i.funcs[*f as usize].outer.is_none());
        if let (Some(f), None) = (roots.next(), roots.next()) {
            let x = &i.funcs[f as usize];
            let special = x.symbol.starts_with("internal/abi.EscapeNonString[") || known.contains(&x.symbol);
            // A recursive function is inlined into others once, unless it is bulky (design/o2/10-recursive-inlining.md). Its own
            // calls stay calls: costs are set only after the component is done, and copies are not inlined into again.
            let recursive = refers(&i.funcs[f as usize].body, f);
            if !special && !c.iter().any(|g| *g != f && refers(&i.funcs[*g as usize].body, f)) {
                let costs = i.inlinable(f).filter(|_| !recursive || !i.is_bulky(f));
                let (cost, real) = (costs.map(|c| c.0), costs.map(|c| c.1));
                all.extend(cost.map(|n| (f, n)));
                i.costs[f as usize] = cost.filter(|n| *n <= MAX_COST && real.unwrap() <= 2 * MAX_COST);
                i.real_costs[f as usize] = real.filter(|n| *n <= MAX_COST);
                i.discounted[f as usize] = i.costs[f as usize].is_some() && real.unwrap() > MAX_COST;
                // Not by the larger budget of hot calls, which counts all code.
                i.full_costs[f as usize] = if recursive { i.real_costs[f as usize] } else { real };
                i.bulky[f as usize] = cost.is_some() && i.is_bulky(f);
            }
        }
    }
    if std::env::var_os("DYIGO_INLINE_STATS").is_some() {
        let n = i.discounted.iter().filter(|d| **d).count();
        eprintln!("inline: {n} functions inlinable only with cold paths discounted; {} of their calls inlined; {} closures inlined through variables", i.stats.1, i.stats.0);
    }
    p.funcs = std::mem::take(&mut i.funcs);
    find_unused(p);
    all
}

/// Marks the functions that nothing refers to.
fn find_unused(p: &mut Program) {
    fn data(d: &Data, out: &mut Vec<FuncId>) {
        match d {
            Data::Func(f) => out.push(*f),
            Data::Aggregate(v) => v.iter().for_each(|x| data(&x.1, out)),
            Data::Iface(_, x) => data(x, out),
            _ => {}
        }
    }
    fn expr(e: &Expr, out: &mut Vec<FuncId>) {
        if let ExprKind::Func(f) | ExprKind::Closure(f) = e.kind {
            out.push(f);
        }
        e.children(&mut |x| expr(x, out));
    }
    let mut work = vec![p.start];
    work.extend(p.hooks.iter().chain(&p.called));
    work.extend(p.methods.values().flatten().flat_map(|m| [m.func, m.direct]).flatten());
    p.globals.iter().for_each(|g| data(&g.init, &mut work));
    let mut used = vec![false; p.funcs.len()];
    while let Some(f) = work.pop() {
        if std::mem::replace(&mut used[f as usize], true) {
            continue;
        }
        work.extend(p.funcs[f as usize].wrapper_of);
        walk(&p.funcs[f as usize].body, &mut |s| {
            if let Stmt::Call { callee: Callee::Static(g), .. } | Stmt::DeferCallee(Callee::Static(g)) = s {
                work.push(*g);
            }
            s.exprs(&mut |e| expr(e, &mut work));
        });
    }
    for (f, used) in p.funcs.iter_mut().zip(used) {
        if !used {
            f.unused = true;
            f.body = vec![];
        }
    }
}

/// Does the code call `f` or use it as a value?
fn refers(body: &[Stmt], f: FuncId) -> bool {
    fn expr(e: &Expr, f: FuncId) -> bool {
        let mut found = matches!(e.kind, ExprKind::Func(g) if g == f);
        e.children(&mut |x| found |= expr(x, f));
        found
    }
    let mut found = false;
    walk(body, &mut |s| {
        found |= matches!(s, Stmt::Call { callee: Callee::Static(g), .. } if *g == f);
        s.exprs(&mut |e| found |= expr(e, f));
    });
    found
}

fn in_runtime(package: &str) -> bool {
    package == "runtime" || package.starts_with("internal/runtime/")
}
/// The loops of other functions are preempted, those of `//go:nosplit` functions must not be.
/// Does code allocate, on the heap or in the frame?
fn allocates(body: &[Stmt]) -> bool {
    fn expr(e: &Expr) -> bool {
        let mut found = matches!(e.kind, ExprKind::New(_) | ExprKind::SliceLit(..) | ExprKind::Concat(_) | ExprKind::Closure(_) | ExprKind::Convert(_) | ExprKind::ToIface(_));
        e.children(&mut |x| found |= expr(x));
        found
    }
    let mut found = false;
    walk(body, &mut |s| {
        found |= matches!(s, Stmt::MakeSlice { .. } | Stmt::MakeMap { .. } | Stmt::MakeChan { .. } | Stmt::Append { .. } | Stmt::Extend { .. });
        s.exprs(&mut |e| found |= expr(e));
    });
    found
}
fn has_loop(body: &[Stmt]) -> bool {
    let mut found = false;
    walk(body, &mut |s| found |= matches!(s, Stmt::Loop { .. } | Stmt::Goto(_)));
    found
}

struct Inliner<'a> {
    p: &'a mut Program,
    funcs: Vec<Func>,
    /// The cost of inlining, if that is possible.
    costs: Vec<Option<i32>>,
    /// Also of functions that are only inlined where that is hot.
    full_costs: Vec<Option<i32>>,
    /// Costs without the discount of cold branches, for big callers.
    real_costs: Vec<Option<i32>>,
    /// Inlinable only because of the discount: limited in copies like bulky ones.
    discounted: Vec<bool>,
    /// Functions that never return.
    noreturn: Vec<bool>,
    /// For DYIGO_INLINE_STATS.
    stats: (u32, u32),
    /// In the current function: closures of it called once, directly or through a variable, to be inlined (design/o5/03).
    closure_calls: HashSet<FuncId>,
    /// The variables through which they are called.
    closure_vars: HashMap<VarId, FuncId>,
    /// Closures inlined so, whose `Inlined` bodies count in full.
    expanded: HashSet<FuncId>,
    hints: Option<Hints<'a>>,
    /// What a call costs that is not inlined.
    calls: Vec<i32>,
    /// See `is_bulky`.
    bulky: Vec<bool>,
    /// Functions of the runtime with loops, which must not be preempted as those of other functions are.
    keeps: Vec<bool>,

    // State of a function.
    at: u32,
    next_label: LabelId,
    /// The number of calls of each bulky function in the component.
    calls_here: HashMap<FuncId, u32>,
    /// Variables for parameters and results of inlined functions, which the syntax tree of gc
    /// does not have.
    passed: HashSet<VarId>,
    /// Symbols of copied closures.
    names: HashMap<String, u32>,
}

/// What variables, labels and functions of an inlined function become.
#[derive(Default)]
struct Copied {
    vars: HashMap<VarId, VarId>,
    labels: HashMap<LabelId, LabelId>,
    funcs: HashMap<FuncId, FuncId>,
}

impl Inliner<'_> {
    /// The cost of a function, unless it cannot be inlined.
    fn inlinable(&self, f: FuncId) -> Option<(i32, i32)> {
        let x = &self.funcs[f as usize];
        if x.external || x.noinline || x.nosplit && has_loop(&x.body) || x.c_frame || x.uintptr_escapes || x.wrapper || x.frame.is_some() || x.token.is_some() || x.pos == 0 {
            return None;
        }
        let cost = |discount: bool| {
            let mut c = Cost { i: self, params: x.params.clone(), total: 0, possible: true, discount: discount.then_some(f) };
            let n = x.body.len();
            for (i, s) in x.body.iter().enumerate() {
                // The end of the function is no statement in the source.
                if !(i + 1 == n && x.results.is_empty() && matches!(s, Stmt::Return)) {
                    c.stmt(s);
                }
            }
            c.possible.then_some(c.total)
        };
        Some((cost(true)?, cost(false)?))
    }

    /// Does inlining save little more than the call, although it adds much code? That is so for
    /// functions whose statements become calls and several blocks each, unless a result can point
    /// to what they allocate, or a parameter is a function that becomes known.
    fn is_bulky(&self, f: FuncId) -> bool {
        let x = &self.funcs[f as usize];
        let types = &self.p.types;
        let ty = |v: &VarId| self.p.vars[*v as usize].ty;
        if x.results.iter().any(|v| types.has_pointers(ty(v))) || x.params.iter().any(|v| matches!(types.ukind(ty(v)), Kind::Func(_))) {
            return false;
        }
        let mut found = false;
        walk(&x.body, &mut |s| {
            found |= matches!(
                s,
                Stmt::Append { .. } | Stmt::Extend { .. } | Stmt::MakeSlice { .. } | Stmt::MakeMap { .. } | Stmt::MakeChan { .. } | Stmt::MapGet { .. }
                    | Stmt::MapSet { .. } | Stmt::MapSlot { .. } | Stmt::MapDelete { .. } | Stmt::Send(..) | Stmt::Recv { .. } | Stmt::Call { .. } | Stmt::Print { .. }
            );
        });
        found
    }

    fn function(&mut self, f: FuncId) {
        let x = &mut self.funcs[f as usize];
        // Deferred wrappers name the function that they call, for `recover`.
        let mut skip = x.wrapper_of.is_some() || x.external;
        let mut body = std::mem::take(&mut x.body);
        self.next_label = 0;
        let mut size = 0;
        walk_mut(&mut body, &mut |s| {
            skip |= matches!(s, Stmt::DeferCallee(_) | Stmt::Forward { .. });
            self.next_label = self.next_label.max(s.label_mut().map_or(0, |l| *l));
            size += 1;
            s.exprs(&mut |e| size += nodes(e));
        });
        (self.closure_calls, self.closure_vars) = if skip { Default::default() } else { self.closure_calls(f, &body) };
        if !skip {
            for _ in 0..4 {
                self.at = 0;
                body = self.stmts(f, body, if size > BIG { MAX_COST_IN_BIG } else { MAX_COST });
                if !self.devirtualize(&mut body) {
                    break;
                }
            }
        }
        self.funcs[f as usize].body = body;
    }

    fn stmts(&mut self, caller: FuncId, list: Vec<Stmt>, max: i32) -> Vec<Stmt> {
        let mut out = Vec::with_capacity(list.len());
        for mut s in list {
            match s {
                Stmt::At(pos) => self.at = pos,
                Stmt::Call { dsts, callee: Callee::Static(f), args, link: Link::Known }
                    if max >= 0 && ((if max < MAX_COST { self.real_costs[f as usize] } else { self.costs[f as usize] }).is_some_and(|c| c <= max) || self.is_hot(caller, f))
                        && self.at != 0
                        && f != caller
                        && !(self.keeps[f as usize] && !in_runtime(&self.funcs[caller as usize].package))
                        && self.calls_here.get(&f).is_none_or(|n| *n <= MAX_COPIES) =>
                {
                    self.stats.1 += self.discounted[f as usize] as u32;
                    self.expand(caller, f, dsts, args, &mut out);
                    continue;
                }
                // A closure called once through a variable, which allocates (design/o5/03-closure-inlining.md).
                Stmt::Call { dsts, callee, args, .. } if max >= 0 && self.at != 0 && self.closure_target(&callee).is_some() => {
                    let g = self.closure_target(&callee).unwrap();
                    self.closure_calls.remove(&g);
                    self.expanded.insert(g);
                    self.stats.0 += 1;
                    self.expand(caller, g, dsts, args, &mut out);
                    continue;
                }
                // Already done.
                Stmt::Inlined { .. } => {}
                // Nothing is inlined into cold branches, which are copied into callers as they are.
                Stmt::If(_, ref mut a, ref mut b) => {
                    for branch in [a, b] {
                        let m = if self.is_cold(caller, branch) { -1 } else { max };
                        let at = self.at;
                        *branch = self.stmts(caller, std::mem::take(branch), m);
                        self.at = at;
                    }
                }
                _ => s.blocks_mut(&mut |b| {
                    let at = self.at;
                    *b = self.stmts(caller, std::mem::take(b), max);
                    self.at = at;
                }),
            }
            out.push(s);
        }
        out
    }

    /// Is `body`, a branch of an `if` in `f`, cold: does it end in a panic, or return a non-nil error (design/o5/02-cold-paths.md)?
    fn is_cold(&self, f: FuncId, body: &[Stmt]) -> bool {
        let x = &self.funcs[f as usize];
        if in_runtime(&x.package) {
            return false;
        }
        if self.ends_without_return(body) {
            return true;
        }
        let Some(Stmt::Return) = body.iter().rev().find(|s| !matches!(s, Stmt::At(_))) else { return false };
        let Some(&err) = x.results.last() else { return false };
        if self.p.types.name(self.p.vars[err as usize].ty) != "error" {
            return false;
        }
        let value = body.iter().rev().find_map(|s| match s {
            Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), e) if *v == err => Some(e),
            _ => None,
        });
        let value = match value.map(|e| &e.kind) {
            Some(ExprKind::Var(t)) => body.iter().find_map(|s| match s {
                Stmt::Declare(v, e) if v == t => Some(e),
                _ => None,
            }).or(value),
            _ => value,
        };
        value.is_some_and(|e| !matches!(e.kind, ExprKind::Zero))
    }
    /// The closure of the current function that a call reaches, if it is to be inlined.
    fn closure_target(&self, c: &Callee) -> Option<FuncId> {
        let g = match c {
            Callee::Static(g) => *g,
            Callee::Value(Expr { kind: ExprKind::Var(v), .. }) | Callee::Known(_, Expr { kind: ExprKind::Var(v), .. }) => *self.closure_vars.get(v)?,
            _ => return None,
        };
        self.closure_calls.contains(&g).then_some(g)
    }
    /// The closures of `f` that allocate and that `f` calls once (twice, for loops in two versions), directly or through a variable
    /// that holds nothing else,
    /// and those variables.
    fn closure_calls(&self, f: FuncId, body: &[Stmt]) -> (HashSet<FuncId>, HashMap<VarId, FuncId>) {
        let (mut out, mut vars) = (HashSet::default(), HashMap::default());
        if in_runtime(&self.funcs[f as usize].package) {
            return (out, vars);
        }
        let mut decls: HashMap<VarId, (u32, Option<FuncId>)> = HashMap::default();
        let mut through: HashMap<VarId, u32> = HashMap::default();
        let mut direct: HashMap<FuncId, u32> = HashMap::default();
        walk(body, &mut |s| match s {
            Stmt::Declare(v, e) => {
                let d = decls.entry(*v).or_default();
                d.0 += 1;
                d.1 = match e.kind {
                    ExprKind::Closure(g) | ExprKind::Func(g) => Some(g),
                    _ => None,
                };
            }
            Stmt::Call { callee: Callee::Value(Expr { kind: ExprKind::Var(v), .. }) | Callee::Known(_, Expr { kind: ExprKind::Var(v), .. }), .. } => {
                *through.entry(*v).or_default() += 1
            }
            Stmt::Call { callee: Callee::Static(g), .. } => *direct.entry(*g).or_default() += 1,
            _ => {}
        });
        let mut count: HashMap<FuncId, u32> = direct;
        for (v, (n, g)) in &decls {
            let Some(g) = g else { continue };
            let x = &self.p.vars[*v as usize];
            let calls = through.get(v).copied().unwrap_or(0);
            if *n == 1 && x.owner == f && !x.reassigned && !x.addr_taken {
                vars.insert(*v, *g);
                *count.entry(*g).or_default() += calls;
            } else if calls > 0 {
                // Called through a variable that may hold something else: not counted, and not inlined.
                *count.entry(*g).or_default() += 3;
            }
        }
        for (g, n) in count {
            let x = &self.funcs[g as usize];
            // Twice: loops have a second version without checks of bounds (bounds.rs), with the same calls.
            if n <= 2 && x.outer == Some(f) && self.inlinable(g).is_some_and(|c| c.1 <= 2 * MAX_COST) && allocates(&x.body) {
                out.insert(g);
            }
        }
        (out, vars)
    }
    /// Does `body` end in a panic or a call of a function that never returns?
    fn ends_without_return(&self, body: &[Stmt]) -> bool {
        matches!(body.iter().rev().find(|s| !matches!(s, Stmt::At(_))),
            Some(Stmt::Panic(_) | Stmt::PanicRangeState(_)))
            || matches!(body.iter().rev().find(|s| !matches!(s, Stmt::At(_))),
                Some(Stmt::Call { callee: Callee::Static(g), .. }) if self.noreturn[*g as usize])
    }

    /// Is the call of `f` at the current position of `caller` hot, and `f` not too large?
    fn is_hot(&self, caller: FuncId, f: FuncId) -> bool {
        let Some(h) = self.hints.filter(|_| self.full_costs[f as usize].is_some_and(|c| c <= MAX_COST_HOT)) else { return false };
        let name = &self.funcs[f as usize].name;
        h.called(&self.funcs[caller as usize], self.at).iter().any(|c| c.1 >= h.profile.hot && c.0 == *name)
    }

    /// Calls methods of interface values directly if the dynamic type is known. Returns whether
    /// there were any.
    fn devirtualize(&self, body: &mut [Stmt]) -> bool {
        // Variables that are assigned only once, with values in an interface.
        let mut dynamic: HashMap<VarId, Ty> = HashMap::default();
        let dynamic_type = |e: &Expr, dynamic: &HashMap<VarId, Ty>| match &e.kind {
            ExprKind::ToIface(x) if !self.p.types.is_interface(x.ty) => Some(x.ty),
            ExprKind::Var(v) => dynamic.get(v).copied(),
            _ => None,
        };
        walk(body, &mut |s| {
            let Stmt::Declare(v, e) = s else { return };
            let x = &self.p.vars[*v as usize];
            if let (false, false, Some(t)) = (x.reassigned, x.addr_taken, dynamic_type(e, &dynamic)) {
                dynamic.insert(*v, t);
            }
        });
        let mut found = false;
        walk_mut(body, &mut |s| {
            let Stmt::Call { callee, args, .. } = s else { return };
            let Callee::Method(x, i) = callee else { return };
            let Some(t) = dynamic_type(x, &dynamic) else { return };
            let Kind::Interface(methods) = self.p.types.ukind(x.ty) else { unreachable!() };
            let table = self.p.methods.get(&t).into_iter().flatten();
            let Some(wrapper) = table.filter(|m| m.name == methods[*i].0).find_map(|m| m.func) else { return };
            // Only methods declared for this very type, not promoted ones.
            let Some(m) = self.funcs[wrapper as usize].wrapper_of.or((!self.funcs[wrapper as usize].wrapper).then_some(wrapper)) else { return };
            let f = &self.funcs[m as usize];
            if f.params.first().is_none_or(|v| self.p.vars[*v as usize].ty != t) {
                return;
            }
            args.insert(0, Expr::new(t, ExprKind::Unpack(Box::new(x.clone()))));
            *callee = Callee::Static(m);
            found = true;
        });
        found
    }

    fn expand(&mut self, caller: FuncId, f: FuncId, dsts: Vec<Option<VarId>>, args: Vec<Expr>, out: &mut Vec<Stmt>) {
        let mut c = Copied::default();
        c.funcs.insert(f, caller);
        let (params, results) = (self.funcs[f as usize].params.clone(), self.funcs[f as usize].results.clone());
        for (v, a) in params.iter().zip(args) {
            let v = self.var(*v, &mut c);
            self.passed.insert(v);
            out.push(Stmt::Declare(v, a));
        }
        let mut body = vec![];
        self.next_label += 1;
        let label = self.next_label;
        let mut code = self.funcs[f as usize].body.clone();
        for r in &results {
            let v = self.var(*r, &mut c);
            self.passed.insert(v);
            // A return statement sets unnamed results. If there is only one, it can declare them.
            let mut sets = 0;
            walk(&code, &mut |s| {
                s.dsts(&mut |v| sets += 2 * (v == *r) as u32);
                sets += matches!(s, Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), _) if v == r) as u32;
            });
            if sets == 1 && self.p.vars[*r as usize].name.is_empty() && !self.p.vars[*r as usize].captured {
                walk_mut(&mut code, &mut |s| {
                    if let Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), e) = s {
                        if v == r {
                            *s = Stmt::Declare(*r, std::mem::replace(e, Expr::bool(false)));
                        }
                    }
                });
                self.p.vars[v as usize].reassigned = false;
            } else {
                body.push(Stmt::Declare(v, Expr::zero(self.p.vars[v as usize].ty)));
            }
        }
        self.copy(&mut code, &mut c, Some(label));
        if let Some(Stmt::Break(l)) = code.last() {
            if *l == label {
                code.pop();
            }
        }
        body.push(Stmt::Block { label, body: code });
        out.push(Stmt::Inlined { func: f, body });
        out.push(Stmt::At(self.at));
        for (d, r) in dsts.into_iter().zip(results) {
            let Some(d) = d else { continue };
            let x = &self.p.vars[d as usize];
            let (temp, e) = (x.name == ".t", Expr::new(x.ty, ExprKind::Var(c.vars[&r])));
            out.push(if temp { Stmt::Declare(d, e) } else { Stmt::Assign(Some(Expr::new(x.ty, ExprKind::Var(d))), e) });
        }
    }

    /// The variable in the copy, if it belongs to a copied function.
    fn var(&mut self, v: VarId, c: &mut Copied) -> VarId {
        let mut x = self.p.vars[v as usize].clone();
        let Some(owner) = c.funcs.get(&x.owner) else { return v };
        x.owner = *owner;
        *c.vars.entry(v).or_insert_with(|| {
            self.p.vars.push(x);
            self.p.vars.len() as VarId - 1
        })
    }
    /// Renames everything in a copy of code. Returning means leaving `end`, if given.
    fn copy(&mut self, body: &mut [Stmt], c: &mut Copied, end: Option<LabelId>) {
        walk_mut(body, &mut |s| {
            if let (Stmt::Return, Some(l)) = (&*s, end) {
                *s = Stmt::Break(l);
                return;
            }
            if let (Some(l), Some(_)) = (s.label_mut(), end) {
                *l = *c.labels.entry(*l).or_insert_with(|| {
                    self.next_label += 1;
                    self.next_label
                });
            }
            s.vars_mut(&mut |v| *v = self.var(*v, c));
            s.exprs_mut(&mut |e| self.copy_expr(e, c));
        });
    }
    fn copy_expr(&mut self, e: &mut Expr, c: &mut Copied) {
        match &mut e.kind {
            ExprKind::Var(v) => *v = self.var(*v, c),
            ExprKind::Closure(f) => *f = self.closure(*f, c),
            _ => e.children_mut(&mut |x| self.copy_expr(x, c)),
        }
    }
    /// A copy of a closure with captured variables.
    fn closure(&mut self, f: FuncId, c: &mut Copied) -> FuncId {
        if let Some(g) = c.funcs.get(&f) {
            return *g;
        }
        let x = &self.funcs[f as usize];
        let old = x.outer.expect("a closure is in a function");
        let outer = c.funcs[&old];
        let (from, to) = (&self.funcs[old as usize], &self.funcs[outer as usize]);
        // The name that gc gives it: caller.callee.func1
        let callee = from.name.rsplit('/').next().unwrap().split_once('.').map_or("", |n| n.1);
        let own = x.name.strip_prefix(&from.name).unwrap_or(".func");
        let name = if from.outer.is_some() { format!("{}{own}", to.name) } else { format!("{}.{callee}{own}", to.name) };
        let base = format!("{}~{}", to.symbol, x.symbol);
        let n = self.names.entry(base.clone()).or_default();
        *n += 1;
        let symbol = if *n == 1 { base } else { format!("{base}~{n}") };
        let copy = Func {
            symbol, name, wrapper: x.wrapper, package: to.package.clone(), pos: x.pos, end: x.end, params: vec![], results: vec![], captures: vec![],
            body: vec![], frame: None, token: None, external: false, unused: false, noinline: x.noinline, nosplit: x.nosplit, c_frame: false, outer: Some(outer), noescape: false,
            uintptr_escapes: false, wrapper_of: x.wrapper_of, abi0: None, abi0_entry: None,
        };
        self.funcs.push(copy);
        self.costs.push(None);
        self.full_costs.push(None);
        self.real_costs.push(None);
        self.discounted.push(false);
        self.noreturn.push(false);
        self.bulky.push(false);
        self.keeps.push(false);
        self.calls.push(CALL);
        let g = self.funcs.len() as FuncId - 1;
        c.funcs.insert(f, g);
        let x = &self.funcs[f as usize];
        let (params, results, captures, mut body) = (x.params.clone(), x.results.clone(), x.captures.clone(), x.body.clone());
        // Closures have labels of their own, which need not change.
        self.copy(&mut body, c, None);
        let mut vars = |v: Vec<VarId>| v.into_iter().map(|v| self.var(v, c)).collect::<Vec<_>>();
        let (params, results, captures) = (vars(params), vars(results), vars(captures));
        let hidden = [self.funcs[f as usize].frame, self.funcs[f as usize].token].map(|v| v.map(|v| self.var(v, c)));
        let x = &mut self.funcs[g as usize];
        (x.params, x.results, x.captures, x.body) = (params, results, captures, body);
        [x.frame, x.token] = hidden;
        g
    }
}

fn nodes(e: &Expr) -> i32 {
    let mut n = 1;
    e.children(&mut |x| n += nodes(x));
    n
}

struct Cost<'a> {
    i: &'a Inliner<'a>,
    /// Parameters, and temporaries with their values.
    params: Vec<VarId>,
    total: i32,
    possible: bool,
    /// The function, if cold branches count less.
    discount: Option<FuncId>,
}

/// Counts as gc does for its syntax tree: temporaries that only the lowering has made are free.
impl Cost<'_> {
    fn is_temp(&self, v: VarId) -> bool {
        self.i.p.vars[v as usize].name.starts_with('.') || self.i.passed.contains(&v)
    }
    fn stmt(&mut self, s: &Stmt) {
        // A closure inlined through a variable counts as its code.
        if let Stmt::Inlined { func, body } = s {
            if self.i.expanded.contains(func) {
                return body.iter().for_each(|s| self.stmt(s));
            }
        }
        if let Stmt::Inlined { func, .. } = s {
            let f = *func as usize;
            self.total += 2 + if self.i.calls[f] == 0 { 0 } else { self.i.costs[f].unwrap_or(0) };
            return;
        }
        match s {
            // Counters and states of range loops.
            Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), _) if self.i.p.vars[*v as usize].name.starts_with('.') => return,
            Stmt::If(_, body, _) if matches!(body[..], [Stmt::PanicRangeState(_)]) => return,
            // A case of a switch.
            Stmt::If(Expr { kind: ExprKind::Compare(_, x, y), .. }, body, _)
                if matches!(body[..], [Stmt::Goto(_)]) && matches!(x.kind, ExprKind::Var(v) if self.is_temp(v)) =>
            {
                return self.expr(y);
            }
            // The condition of a loop.
            Stmt::If(Expr { kind: ExprKind::Unary(UnOp::Not, c), .. }, body, _) if matches!(body[..], [Stmt::Break(_)]) => return self.expr(c),
            Stmt::Declare(v, Expr { kind: ExprKind::Var(u), .. }) if self.is_temp(*v) && self.params.contains(u) => self.params.push(*v),
            _ => {}
        }
        if let (Some(f), Stmt::If(c, a, b)) = (self.discount, s) {
            self.total += 1;
            self.expr(c);
            for branch in [a, b] {
                if !self.i.is_cold(f, branch) {
                    branch.iter().for_each(|s| self.stmt(s));
                    continue;
                }
                let mut sub = Cost { i: self.i, params: self.params.clone(), total: 0, possible: true, discount: None };
                branch.iter().for_each(|s| sub.stmt(s));
                self.possible &= sub.possible;
                self.total += if sub.total <= COLD_MAX_REAL && !has_loop(branch) { sub.total.min(COLD_MAX) } else { sub.total };
            }
            return;
        }
        self.total += match s {
            Stmt::At(_) | Stmt::Label(_) | Stmt::Block { .. } | Stmt::Goto(_) | Stmt::Break(_) | Stmt::Continue(_) => 0,
            Stmt::Declare(v, e) => match &e.kind {
                _ if self.is_temp(*v) => 0,
                ExprKind::Zero => 2,
                _ => 3,
            },
            // To a result variable, which is part of the return statement.
            Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), _) if self.i.p.vars[*v as usize].name.is_empty() => -1,
            Stmt::Call { callee, .. } => match callee {
                Callee::Static(f) => {
                    let symbol = &*self.i.funcs[*f as usize].symbol;
                    self.possible &= !matches!(symbol, "internal/runtime/sys.GetCallerPC" | "internal/runtime/sys.GetCallerSP" | "runtime.GC"
                        | "runtime.entersyscall" | "runtime.entersyscallblock");
                    2 + self.i.calls[*f as usize]
                }
                Callee::Value(Expr { kind: ExprKind::Var(v), .. }) if self.params.contains(v) => 1 + PARAM_CALL,
                Callee::Value(_) | Callee::Known(..) | Callee::Method(..) => 1 + CALL,
            },
            Stmt::Go(_) | Stmt::Defer { .. } | Stmt::DeferCallee(_) | Stmt::Recover { .. } | Stmt::Select { .. } => {
                self.possible = false;
                0
            }
            Stmt::Panic(_) => 1,
            _ => 1,
        };
        s.exprs(&mut |e| self.expr(e));
        s.blocks(&mut |b| b.iter().for_each(|s| self.stmt(s)));
    }
    fn expr(&mut self, e: &Expr) {
        self.total += match &e.kind {
            ExprKind::Var(v) => !self.is_temp(*v) as i32,
            ExprKind::Closure(_) => 16,
            ExprKind::Func(f) if self.i.funcs[*f as usize].outer.is_some() => 16,
            // A selector through a pointer is one node.
            ExprKind::Deref(_) | ExprKind::Zero => 0,
            ExprKind::SliceLit(..) => 2,
            ExprKind::Convert(x) if self.i.p.types.under(x.ty) == self.i.p.types.under(e.ty) => 0,
            _ => 1,
        };
        e.children(&mut |x| self.expr(x));
    }
}
