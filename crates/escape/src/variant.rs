//! Variants of functions that return new objects in memory of the caller.
//!
//! A function like
//!
//! ```text
//!     func children(n *Node) []*Node { return []*Node{n.left, n.right} }
//! ```
//!
//! allocates on the heap, since its frame is gone when the caller uses the result. If the caller does not keep the
//! result, it can as well give the function some memory in its own frame: it calls a variant that has the address of this
//! memory as an additional first parameter, and whose allocations are there (`Storage::Caller`).
//!
//! What can be there goes to results and to no other place that outlives the function, has a constant size, and is made
//! at most once per call. The graph of the function is solved a second time for this, with `Graph::returns`. The caller
//! treats the memory like an allocation of its own (`Analysis::calls`); if that goes only to its results, its own variant passes
//! memory of its caller on. Objects that are only excluded by their size stay on the heap. They may hold addresses of the others,
//! since all of them are gone for the caller at the same time, and the collector passes over addresses of the stack.
//!
//! The official compiler has nothing like this: it only avoids the allocation if it inlines the function.

use super::*;

/// The most bytes for one call.
const MAX_BUFFER: u64 = 2048;

/// A call of a function that has a variant.
pub(crate) struct Call {
    pub at: *const Stmt,
    pub callee: FuncId,
    /// The memory for its results.
    pub loc: LocId,
}

#[derive(Clone, Copy)]
pub(crate) struct Variant {
    pub func: FuncId,
    pub size: u64,
    /// The memory can hold addresses of itself.
    pub nested: bool,
}

impl Analysis<'_> {
    /// Can function `f` have a variant at all?
    fn can_vary(&self, f: FuncId) -> bool {
        let x = &self.funcs[f as usize];
        // reflect keeps names that it has made with a function that is declared not to (addReflectOff).
        let reflect = matches!(&*x.package, "reflect" | "internal/abi" | "internal/reflectlite");
        let runtime = x.package == "runtime" || x.package.starts_with("internal/runtime/") || x.package.starts_with("runtime/");
        !(runtime || reflect || x.external || x.noinline || x.nosplit || x.c_frame || x.wrapper || x.uintptr_escapes || x.frame.is_some() || x.token.is_some() || x.outer.is_some())
            && x.results.iter().any(|v| self.p.types.has_pointers(self.p.vars[*v as usize].ty))
            && !self.p.collecting.contains(&f)
    }

    /// Makes the variant of the only function of a batch, if it has allocations for the caller's memory. `g` is the graph before its solution.
    pub(crate) fn vary(&mut self, list: &[FuncId], body: &[Stmt], mut g: Graph) {
        let [f] = *list else { return };
        if !self.can_vary(f) {
            return;
        }
        g.returns = true;
        g.solve(self);
        let sites = self.sites[0].1.clone();
        let returned = |l: LocId| l != BLANK && g.has(l, RETURNED) && !g.has(l, ESCAPES);
        // Gives places to allocations and calls, in the order of the text.
        let (mut size, mut places) = (0u64, HashMap::default());
        let mut place = |n: u64| {
            let off = size;
            (n > 0 && off + n <= MAX_BUFFER).then(|| {
                size = (off + n).next_multiple_of(8);
                off
            })
        };
        let mut calls = vec![];
        let mut closures = false;
        walk(body, &mut |s| {
            if let Stmt::Call { .. } = s {
                let c = self.calls.iter().find(|c| std::ptr::eq(c.at, s)).and_then(|c| {
                    let v = self.variants.get(&c.callee)?;
                    match () {
                        _ if returned(c.loc) => place(v.size).map(|off| (*v, Storage::Caller(off))),
                        _ if g.has(c.loc, ESCAPES) => None,
                        _ => Some((*v, Storage::Stack)),
                    }
                });
                calls.push(c);
            }
            if let (Stmt::MakeSlice { mem: Storage::Site(n), .. } | Stmt::Append { mem: Storage::Site(n), .. }, Some(bytes)) = (s, self.bytes(s)) {
                let n = *n;
                if returned(sites[n as usize]) {
                    places.extend(place(bytes).map(|off| (n, off)));
                }
            }
            s.exprs(&mut |e| self.places(e, &mut |n, bytes| {
                if returned(sites[n as usize]) {
                    places.extend(place(bytes).map(|off| (n, off)));
                }
            }, &mut closures));
        });
        if size == 0 || closures {
            return;
        }

        let id = self.funcs.len() as FuncId;
        let mut body = body.to_vec();
        self.decide(&mut body, &sites, &g, &places);
        let mut at = 0;
        walk_mut(&mut body, &mut |s| {
            if let Stmt::Call { callee, args, .. } = s {
                if let Some((v, mem)) = calls[at] {
                    redirect(callee, args, v, mem);
                }
                at += 1;
            }
        });
        // Variables and labels of its own.
        let mut c = Copy { old: f, new: id, vars: HashMap::default(), labels: HashMap::default() };
        let heap = |x: &Self, v: VarId| x.p.vars[v as usize].by_ref() && x.vars.get(&v).is_some_and(|i| g.has(i.loc, ESCAPES | RETURNED));
        let x = &self.funcs[f as usize];
        let (mut params, results) = (x.params.clone(), x.results.clone());
        let mut func = Func {
            symbol: format!("{}$buf", x.symbol), name: x.name.clone(), package: x.package.clone(), pos: x.pos, end: x.end, ..Func::default()
        };
        walk_mut(&mut body, &mut |s| {
            if let Some(l) = s.label_mut() {
                let new = &mut self.next_label;
                *l = *c.labels.entry(*l).or_insert_with(|| {
                    *new += 1;
                    *new
                });
            }
        });
        walk_mut(&mut body, &mut |s| {
            s.vars_mut(&mut |v| *v = self.copy(*v, &mut c, &heap));
            s.exprs_mut(&mut |e| self.copy_expr(e, &mut c, &heap));
        });
        params.iter_mut().for_each(|v| *v = self.copy(*v, &mut c, &heap));
        func.results = results.into_iter().map(|v| self.copy(v, &mut c, &heap)).collect();
        let buffer = Var {
            name: ".buf".into(), ty: Basic::UnsafePointer.ty(), owner: id, addr_taken: false, captured: false, reassigned: false, changed: false, heap: false,
        };
        params.insert(0, self.new_var(buffer));
        (func.params, func.body) = (params, body);

        self.returns[f as usize] = self.funcs[f as usize].params.iter().map(|v| {
            let mut l = g.locs[self.vars[v].loc as usize].leaks;
            l.optimize();
            l
        }).collect();
        self.funcs.push(func);
        self.done.push(true);
        self.leaks.push(vec![]);
        self.returns.push(vec![]);
        self.variants.insert(f, Variant { func: id, size, nested: g.nested });
    }

    /// The calls of the functions in `list` that use a variant, by their numbers in the text.
    pub(crate) fn own_calls(&self, body: &[Stmt], g: &Graph) -> Vec<Option<Variant>> {
        let mut out = vec![];
        walk(body, &mut |s| {
            if let Stmt::Call { .. } = s {
                let c = self.calls.iter().find(|c| std::ptr::eq(c.at, s)).filter(|c| !g.has(c.loc, ESCAPES));
                out.push(c.and_then(|c| self.variants.get(&c.callee)).copied());
            }
        });
        out
    }

    /// The size of the memory of a statement that allocates, if it can be in memory of the caller.
    fn bytes(&self, s: &Stmt) -> Option<u64> {
        let types = &self.p.types;
        let slice = |v: &VarId| types.size_align(types.elem(self.p.vars[*v as usize].ty)).0;
        match s {
            Stmt::MakeSlice { dst, cap, .. } => {
                let size = slice(dst).max(1);
                let n = self.constant(cap).map_or(Some(MAX_VARIABLE / size), |n| u64::try_from(n).ok())?;
                n.checked_mul(size)
            }
            Stmt::Append { dst, elems, spread, .. } => {
                let size = slice(dst).max(1);
                let n = MAX_FIRST / size;
                // A spread fits or not at run time (design/o3/14-spread-appends-in-frame.md).
                let fits = if spread.is_some() { n > 0 } else { n >= elems.len() as u64 };
                fits.then_some(n * size)
            }
            _ => None,
        }
    }
    /// Calls `f` for the allocations in an expression.
    fn places(&self, e: &Expr, f: &mut dyn FnMut(u32, u64), closures: &mut bool) {
        let types = &self.p.types;
        let size = |t: Ty| types.size_align(t).0;
        if let Storage::Site(n) = e.mem {
            match &e.kind {
                ExprKind::New(x) => f(n, size(x.ty)),
                ExprKind::SliceLit(k, _) => f(n, size(types.elem(e.ty)).saturating_mul(*k as u64)),
                ExprKind::ToIface(x) if !types.is_interface(x.ty) && !types.is_direct(x.ty) => f(n, size(x.ty)),
                _ => {}
            }
        }
        *closures |= matches!(e.kind, ExprKind::Closure(_));
        e.children(&mut |x| self.places(x, f, closures));
    }

    fn new_var(&mut self, x: Var) -> VarId {
        self.new_vars.push(x);
        (self.p.vars.len() + self.new_vars.len()) as VarId - 1
    }
    fn copy(&mut self, v: VarId, c: &mut Copy, heap: &dyn Fn(&Self, VarId) -> bool) -> VarId {
        if let Some(n) = c.vars.get(&v) {
            return *n;
        }
        let mut x = self.p.vars[v as usize].clone();
        assert_eq!(x.owner, c.old, "a variable of another function");
        (x.owner, x.heap) = (c.new, heap(self, v));
        let n = self.new_var(x);
        c.vars.insert(v, n);
        n
    }
    fn copy_expr(&mut self, e: &mut Expr, c: &mut Copy, heap: &dyn Fn(&Self, VarId) -> bool) {
        match &mut e.kind {
            ExprKind::Var(v) => *v = self.copy(*v, c, heap),
            _ => e.children_mut(&mut |x| self.copy_expr(x, c, heap)),
        }
    }
}

struct Copy {
    old: FuncId,
    new: FuncId,
    vars: HashMap<VarId, VarId>,
    labels: HashMap<LabelId, LabelId>,
}

/// Makes a call one of the variant, with memory for the results.
pub(crate) fn redirect(callee: &mut Callee, args: &mut Vec<Expr>, v: Variant, mem: Storage) {
    *callee = Callee::Static(v.func);
    args.insert(0, Expr { mem, ..Expr::new(Basic::UnsafePointer.ty(), ExprKind::Buffer(v.size)) });
}

/// Removes the variants that nothing calls. They are the functions from number `first`, and `vars` their
/// variables.
pub(crate) fn drop_unused(funcs: &mut Vec<Func>, first: usize, vars: &mut [Var]) {
    let calls = |f: &Func| {
        let mut out = vec![];
        walk(&f.body, &mut |s| {
            if let Stmt::Call { callee: Callee::Static(g), .. } = s {
                if *g as usize >= first {
                    out.push(*g as usize - first);
                }
            }
        });
        out
    };
    let mut used = vec![false; funcs.len() - first];
    let mut work: Vec<_> = funcs[..first].iter().flat_map(calls).collect();
    while let Some(i) = work.pop() {
        if !std::mem::replace(&mut used[i], true) {
            work.extend(calls(&funcs[first + i]));
        }
    }
    let mut ids = vec![0; used.len()];
    let mut n = first;
    for (i, _) in used.iter().enumerate().filter(|u| *u.1) {
        ids[i] = n as FuncId;
        n += 1;
    }
    vars.iter_mut().for_each(|v| v.owner = ids[v.owner as usize - first]);
    let mut i = 0;
    funcs.retain(|_| {
        i += 1;
        i <= first || used[i - 1 - first]
    });
    for f in funcs.iter_mut() {
        walk_mut(&mut f.body, &mut |s| {
            if let Stmt::Call { callee: Callee::Static(g), .. } = s {
                if *g as usize >= first {
                    *g = ids[*g as usize - first];
                }
            }
        });
    }
}
