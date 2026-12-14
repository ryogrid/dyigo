//! Calls of interface methods and func values that can only be a few functions. The whole program is
//! known, also which types can be in interfaces: those with a method table, the same that tells which
//! methods are compiled at all. Only reflect.StructOf can make others that have methods.

use super::*;
use std::collections::BTreeMap;

/// More direct calls are not worth their comparisons.
const MAX: usize = 3;
/// With several targets, the size of the smallest body for which this is worth it: it can be inlined.
const SMALL: i32 = 60;

struct Pass<'a> {
    p: &'a mut Program,
    /// Nothing can be missing in the sets of types.
    closed: bool,
    /// Types by the name and signature of their methods, and the position there.
    by_method: HashMap<(String, Ty), Vec<(Ty, usize)>>,
    implementers: HashMap<Ty, Vec<Ty>>,
    /// Functions whose value is taken, by type.
    values: HashMap<Ty, Vec<FuncId>>,
    sizes: Vec<i32>,
    nil_panic: Option<FuncId>,
    f: FuncId,
    /// Calls by the number of possible targets, of methods and of func values.
    count: [BTreeMap<usize, u32>; 2],
    /// The same by interface and method.
    names: BTreeMap<(String, usize), u32>,
}

/// Puts direct calls in place of others.
pub fn direct_calls(p: &mut Program) {
    // Package reflect itself uses it for the groups of maps, without embedded fields.
    let struct_of = p.funcs.iter().position(|f| f.symbol == "reflect.StructOf").map(|f| f as FuncId);
    let closed = struct_of.is_none_or(|g| !p.funcs.iter().any(|f| f.package != "reflect" && refers(&f.body, g)));
    let mut by_method: HashMap<(String, Ty), Vec<(Ty, usize)>> = HashMap::default();
    for (t, list) in &p.methods {
        for (i, m) in list.iter().enumerate().filter(|m| m.1.func.is_some()) {
            by_method.entry((m.name.clone(), m.sig)).or_default().push((*t, i));
        }
    }
    let mut values: HashMap<Ty, Vec<FuncId>> = HashMap::default();
    let mut add = |t: Ty, f: FuncId| {
        let list = values.entry(t).or_default();
        if !list.contains(&f) {
            list.push(f);
        }
    };
    fn functions(e: &Expr, types: &Types, add: &mut dyn FnMut(Ty, FuncId)) {
        if let ExprKind::Func(f) | ExprKind::Closure(f) = e.kind {
            add(types.under(e.ty), f);
        }
        e.children(&mut |x| functions(x, types, add));
    }
    for f in &p.funcs {
        walk(&f.body, &mut |s| s.exprs(&mut |e| functions(e, &p.types, &mut add)));
    }
    fn data(t: Ty, d: &Data, types: &Types, add: &mut dyn FnMut(Ty, FuncId)) {
        match (d, types.ukind(t)) {
            (Data::Func(f), _) => add(types.under(t), *f),
            (Data::Aggregate(v), Kind::Struct(fields)) => v.iter().for_each(|(i, x)| data(fields[*i as usize].ty, x, types, add)),
            (Data::Aggregate(v), Kind::Array(_, e)) => v.iter().for_each(|(_, x)| data(*e, x, types, add)),
            (Data::Iface(t, x), _) => data(*t, x, types, add),
            _ => {}
        }
    }
    for g in &p.globals {
        data(g.ty, &g.init, &p.types, &mut add);
    }
    let size = |f: &Func| {
        let mut n = 0;
        walk(&f.body, &mut |s| {
            n += 1;
            s.exprs(&mut |e| n += nodes(e));
        });
        if f.external || f.noinline { i32::MAX } else { n }
    };
    let sizes = p.funcs.iter().map(size).collect();
    let nil_panic = p.funcs.iter().position(|f| f.symbol == "rt_panic_nil").map(|f| f as FuncId);
    let mut x = Pass { p, closed, by_method, implementers: HashMap::default(), values, sizes, nil_panic, f: 0, count: Default::default(), names: Default::default() };
    for f in 0..x.p.funcs.len() {
        // Deferred wrappers name the function that they call, for `recover`.
        let g = &mut x.p.funcs[f];
        let mut skip = g.wrapper_of.is_some();
        walk(&g.body, &mut |s| skip |= matches!(s, Stmt::DeferCallee(_)));
        if !skip {
            let body = std::mem::take(&mut g.body);
            x.f = f as FuncId;
            x.p.funcs[f].body = x.stmts(body);
        }
    }
    if std::env::var_os("DYIGO_DEVIRT").is_some() {
        for (what, count) in ["methods", "func values"].iter().zip(&x.count) {
            let total: u32 = count.values().sum();
            eprintln!("calls of {what}: {total}, by number of targets: {count:?}");
        }
        let mut names: Vec<_> = x.names.iter().collect();
        names.sort_by_key(|n| std::cmp::Reverse(n.1));
        for ((name, targets), calls) in names.iter().take(40) {
            eprintln!("{calls:6} calls of {name}, {targets} targets");
        }
    }
}

impl Pass<'_> {
    /// The types with methods that can be in interface `t`, in an order that does not depend on the program.
    fn implementers(&mut self, t: Ty) -> Vec<Ty> {
        let t = self.p.types.under(t);
        if let Some(v) = self.implementers.get(&t) {
            return v.clone();
        }
        let Kind::Interface(methods) = self.p.types.ukind(t) else { unreachable!() };
        let mut sets: Vec<&[(Ty, usize)]> = methods.iter().map(|m| self.by_method.get(m).map_or(&[][..], |v| v)).collect();
        sets.sort_by_key(|s| s.len());
        let mut found: Vec<Ty> = sets.first().map_or(vec![], |s| s.iter().map(|x| x.0).collect());
        for s in &sets[1..] {
            let have: HashSet<Ty> = s.iter().map(|x| x.0).collect();
            found.retain(|t| have.contains(t));
        }
        found.sort_by_cached_key(|t| self.p.types.link_name(*t));
        self.implementers.insert(t, found.clone());
        found
    }

    fn stmts(&mut self, list: Vec<Stmt>) -> Vec<Stmt> {
        let mut out = Vec::with_capacity(list.len());
        for mut s in list {
            s.blocks_mut(&mut |b| *b = self.stmts(std::mem::take(b)));
            match s {
                Stmt::Call { dsts, callee: Callee::Method(x, i), args, link } => self.method(dsts, x, i, args, link, &mut out),
                Stmt::Call { dsts, callee: Callee::Value(e), args, link } => self.value(dsts, e, args, link, &mut out),
                _ => out.push(s),
            }
        }
        out
    }

    /// A temporary with the value of `e`, unless that is simple.
    fn temp(&mut self, e: Expr, out: &mut Vec<Stmt>) -> Expr {
        if e.is_const() || matches!(e.kind, ExprKind::Var(_)) {
            return e;
        }
        self.p.vars.push(Var { name: ".t".into(), ty: e.ty, owner: self.f, addr_taken: false, captured: false, reassigned: false, changed: false, heap: false });
        let v = self.p.vars.len() as VarId - 1;
        let x = Expr { ty: e.ty, pos: e.pos, mem: Storage::Heap, kind: ExprKind::Var(v) };
        out.push(Stmt::Declare(v, e));
        x
    }
    fn several(&mut self, dsts: &[Option<VarId>]) {
        dsts.iter().flatten().for_each(|v| self.p.vars[*v as usize].reassigned = true);
    }

    fn method(&mut self, dsts: Vec<Option<VarId>>, x: Expr, i: usize, args: Vec<Expr>, link: Link, out: &mut Vec<Stmt>) {
        let types = self.implementers(x.ty);
        *self.count[0].entry(types.len()).or_default() += 1;
        let Kind::Interface(methods) = self.p.types.ukind(x.ty) else { unreachable!() };
        let m = methods[i].clone();
        *self.names.entry((format!("{}.{}", self.p.types.name(x.ty), m.0), types.len())).or_default() += 1;
        let target = |t: &Ty| self.by_method[&m].iter().find(|x| x.0 == *t).and_then(|x| self.p.methods[t][x.1].func);
        // The method with a receiver of the type, or what takes the data word.
        let targets: Vec<(Ty, FuncId, bool)> = types.iter().filter_map(|t| {
            let f = target(t)?;
            let own = |f: &FuncId| self.p.funcs[*f as usize].params.first().is_some_and(|v| self.p.vars[*v as usize].ty == *t);
            let g = self.p.funcs[f as usize].wrapper_of.filter(own).or(Some(f).filter(|f| !self.p.funcs[*f as usize].wrapper && own(f)));
            Some((*t, g.unwrap_or(f), g.is_some()))
        }).collect();
        let small = targets.iter().any(|t| self.sizes[t.1 as usize] <= SMALL);
        if self.closed && targets.len() == types.len() && !types.is_empty() {
            let key = (self.p.types.under(x.ty), i);
            if !self.p.targets.contains_key(&key) {
                let mut list: Vec<_> = types.iter().filter_map(target).collect();
                list.sort();
                list.dedup();
                self.p.targets.insert(key, list);
            }
        }
        let (Some(panic), true) = (self.nil_panic, self.closed && targets.len() == types.len() && (targets.len() == 1 || (2..=MAX).contains(&targets.len()) && small)) else {
            return out.push(Stmt::Call { dsts, callee: Callee::Method(x, i), args, link });
        };
        let args: Vec<_> = args.into_iter().map(|a| self.temp(a, out)).collect();
        let x = self.temp(x, out);
        let nil = Expr::new(Basic::Bool.ty(), ExprKind::IsNil(Box::new(x.clone())));
        out.push(Stmt::If(nil, vec![Stmt::Call { dsts: vec![], callee: Callee::Static(panic), args: vec![], link: Link::Known }], vec![]));
        if targets.len() > 1 {
            self.several(&dsts);
        }
        let call = |(t, f, own): &(Ty, FuncId, bool)| {
            let recv = if *own { Expr::new(*t, ExprKind::Unpack(Box::new(x.clone()))) } else { Expr::new(Basic::UnsafePointer.ty(), ExprKind::DataPtr(Box::new(x.clone()))) };
            let args = std::iter::once(recv).chain(args.iter().cloned()).collect();
            Stmt::Call { dsts: dsts.clone(), callee: Callee::Static(*f), args, link }
        };
        let mut rest = targets.iter().rev();
        let mut code = vec![call(rest.next().unwrap())];
        for t in rest {
            let is = Expr::new(Basic::Bool.ty(), ExprKind::TypeIs(Box::new(x.clone()), t.0));
            code = vec![Stmt::If(is, vec![call(t)], code)];
        }
        out.extend(code);
    }

    /// Others may be made by reflection or come from C, so the original call stays.
    fn value(&mut self, dsts: Vec<Option<VarId>>, e: Expr, args: Vec<Expr>, link: Link, out: &mut Vec<Stmt>) {
        let targets = self.values.get(&self.p.types.under(e.ty)).cloned().unwrap_or_default();
        *self.count[1].entry(targets.len()).or_default() += 1;
        let direct = matches!(e.kind, ExprKind::Func(_) | ExprKind::Closure(_));
        if direct || targets.is_empty() || targets.len() > 2 || !targets.iter().any(|f| self.sizes[*f as usize] <= SMALL) {
            return out.push(Stmt::Call { dsts, callee: Callee::Value(e), args, link });
        }
        let args: Vec<_> = args.into_iter().map(|a| self.temp(a, out)).collect();
        let e = self.temp(e, out);
        self.several(&dsts);
        let call = |callee| Stmt::Call { dsts: dsts.clone(), callee, args: args.clone(), link };
        let mut code = vec![call(Callee::Value(e.clone()))];
        for f in targets {
            let word = |e| Box::new(Expr::new(Basic::Uintptr.ty(), ExprKind::CodePtr(Box::new(e))));
            let same = Expr::new(Basic::Bool.ty(), ExprKind::Compare(CmpOp::Eq, word(e.clone()), word(Expr::new(e.ty, ExprKind::Func(f)))));
            let some = Expr::new(Basic::Bool.ty(), ExprKind::Unary(UnOp::Not, Box::new(Expr::new(Basic::Bool.ty(), ExprKind::IsNil(Box::new(e.clone()))))));
            let is = Expr::new(Basic::Bool.ty(), ExprKind::AndAnd(Box::new(some), Box::new(same)));
            let own = if self.p.funcs[f as usize].captures.is_empty() { Callee::Static(f) } else { Callee::Known(f, e.clone()) };
            code = vec![Stmt::If(is, vec![call(own)], code)];
        }
        out.extend(code);
    }
}
