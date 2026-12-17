//! Calls, function and method values, closures, go and defer.

use crate::types::Found;
use crate::{Lower, TE};
use dyigo_syntax::ast::{self, ExprKind as A};
use dyigo_syntax::parser::unparen;
use dyigo_tir::*;
use dyigo_types2 as t2;
use dyigo_types2::{ObjKind, SelectionKind, E};

impl Lower<'_> {
    /// Is this a generic function to be instantiated by an index expression?
    pub(crate) fn generic_func(&self, e: E) -> bool {
        let x = unparen(e);
        let pos = match &x.kind {
            A::Ident(_) => x.pos,
            A::Selector(_, s) => s.pos,
            _ => return false,
        };
        self.c.info.instances.contains_key(&pos) && !self.is_type(e)
            && !matches!(self.object(x).map(|o| &self.c.obj(o).kind), Some(ObjKind::Var { .. }))
    }
    /// Removes parentheses and explicit type arguments.
    fn strip(&self, e: E) -> E {
        let e = unparen(e);
        match &e.kind {
            A::Index(x, _) if self.generic_func(x) => self.strip(x),
            _ => e,
        }
    }
    /// The instance recorded for a (stripped) function or method name.
    fn instance(&self, e: E) -> Option<(t2::TyList, t2::Ty)> {
        let pos = match &e.kind {
            A::Selector(_, s) => s.pos,
            A::Ident(_) => e.pos,
            _ => return None,
        };
        self.c.info.instances.get(&pos).cloned()
    }
    fn instance_targs(&mut self, e: E) -> Vec<Ty> {
        let targs = self.instance(e).map_or(t2::no_types(), |i| i.0);
        targs.iter().map(|t| self.to_c(*t)).collect()
    }
    fn static_func(&mut self, e: E) -> Option<FuncId> {
        let o = self.object(e)?;
        if !matches!(self.c.obj(o).kind, ObjKind::Func { .. }) {
            return None;
        }
        let targs = self.instance_targs(e);
        Some(self.func_instance(o, targs))
    }

    /// A function, possibly with type arguments, as a value.
    pub(crate) fn expr_func(&mut self, e: E) -> TE {
        let x = self.strip(e);
        if let Some(f) = self.static_func(x) {
            let t = self.func_type(x, e);
            return TE::new(t, ExprKind::Func(f));
        }
        self.expr(x) // a generic method
    }
    /// The instantiated type of a function: that of the outermost expression,
    /// or the one recorded with the instance.
    fn func_type(&mut self, x: E, outer: E) -> Ty {
        match self.instance(x) {
            Some((_, t)) => self.to_c(t),
            None => self.type_of(outer),
        }
    }

    /// Prepares a method call: follows the embedding path from `recv`,
    /// instantiates the method and passes the receiver.
    pub(crate) fn method_callee(&mut self, recv: TE, path: &[usize], found: &Found, targs: Vec<Ty>, args: &mut Vec<TE>) -> Callee {
        let recv = self.walk(recv, path);
        match found {
            Found::Method { named, index } => {
                let mut all = self.targs_of(*named);
                all.extend(targs);
                let decl = self.method_decl(*named, *index);
                let ptr_recv = self.p.types.as_named(*named).unwrap().methods[*index].ptr_recv;
                let f = self.func_instance(decl, all);
                let is_ptr = matches!(self.p.types.kind(recv.ty), Kind::Pointer(_));
                let recv = match (ptr_recv, is_ptr) {
                    (true, false) => {
                        let place = if recv.is_place() {
                            recv
                        } else {
                            let v = self.new_var("", recv.ty);
                            self.push(Stmt::Declare(v, recv));
                            self.var(v)
                        };
                        self.addr_of(place)
                    }
                    (false, true) => recv.deref(&self.p.types),
                    _ => recv,
                };
                args.insert(0, recv);
                Callee::Static(f)
            }
            Found::Interface { index } => Callee::Method(recv, *index),
            Found::Field => unreachable!(),
        }
    }

    /// What a call expression calls. Receivers are added to `args`.
    fn callee(&mut self, fun: E, args: &mut Vec<TE>) -> Callee {
        let x = self.strip(fun);
        if let Some(f) = self.static_func(x) {
            return Callee::Static(f);
        }
        if let A::Selector(r, _) = &x.kind {
            if let Some(sel) = self.c.info.selections.get(&x.id).cloned() {
                if sel.kind == SelectionKind::MethodVal {
                    let recv = self.expr(r);
                    let name = self.obj_name(sel.obj);
                    let (path, found, ..) = self.find(recv.ty, &name).unwrap_or_else(|| panic!("no method {name}"));
                    let targs = self.instance_targs(x);
                    return self.method_callee(recv, &path, &found, targs, args);
                }
            }
        }
        Callee::Value(self.expr(x))
    }

    /// How a call reaches its function.
    fn call_link(&self, fun: E) -> Link {
        let d = self.object(self.strip(fun)).and_then(|o| self.decls.get(&self.c.origin(o)));
        match d {
            Some((d, _)) if d.body.is_none() => if self.links.noescape.contains(&d.pos) { Link::NoEscape } else { Link::Escapes },
            _ => Link::Known,
        }
    }

    fn call_sig(&mut self, fun: E) -> Sig {
        let x = self.strip(fun);
        let t = self.func_type(x, fun);
        match self.p.types.ukind(t) {
            Kind::Func(s) => s.clone(),
            k => panic!("call of {k:?}"),
        }
    }

    /// Evaluates arguments, converts them to the parameter types and packs
    /// variadic ones.
    fn args(&mut self, sig: &Sig, args: &'static [ast::Expr], spread: bool) -> Vec<TE> {
        let fixed = sig.params.len() - sig.variadic as usize;
        let mut vals = vec![];
        let tuple = args.len() == 1 && matches!(self.c.ty(self.tv(&args[0]).typ), t2::Type::Tuple(_));
        if tuple {
            vals = self.call(unparen(&args[0]));
        } else {
            for (i, a) in args.iter().enumerate() {
                let t = if i < fixed || spread { sig.params[i] } else { self.p.types.elem(sig.params[fixed]) };
                vals.push(self.expr_as(a, t));
            }
        }
        let rest = if sig.variadic && !spread { vals.split_off(fixed) } else { vec![] };
        let mut out: Vec<_> = vals.into_iter().zip(&sig.params).map(|(v, t)| self.convert(v, *t)).collect();
        if sig.variadic && !spread {
            let st = sig.params[fixed];
            let et = self.p.types.elem(st);
            if rest.is_empty() {
                out.push(TE::zero(st));
            } else {
                let n = rest.len() as i64;
                let elems = rest.into_iter().enumerate().map(|(i, v)| (i as i64, self.convert(v, et))).collect();
                out.push(TE::new(st, ExprKind::SliceLit(n, elems)));
            }
        }
        out
    }

    /// Lowers a call, conversion or builtin; returns its results.
    pub(crate) fn call(&mut self, e: E) -> Vec<TE> {
        let outer = std::mem::replace(&mut self.at, e.op);
        let v = self.call_at(e);
        self.at = outer;
        v
    }
    fn call_at(&mut self, e: E) -> Vec<TE> {
        let A::Call { fun, args, spread } = &e.kind else { unreachable!("call of {:?}", e.kind) };
        if self.is_type(fun) {
            let t = self.type_of(fun);
            return vec![self.conversion(&args[0], t)];
        }
        if let Some(b) = self.builtin_of(fun) {
            return self.builtin(e, b, args, *spread).into_iter().collect();
        }
        if let Some(v) = self.intrinsic(fun, args) {
            return vec![v];
        }
        let sig = self.call_sig(fun);
        let mut all = vec![];
        let callee = self.callee(fun, &mut all);
        all.extend(self.args(&sig, args, *spread));
        let kept = self.keep_alive(&callee, &mut all);
        let dsts: Vec<_> = sig.results.iter().map(|t| self.dst(*t)).collect();
        let link = self.call_link(fun);
        self.push(Stmt::Call { dsts: dsts.iter().copied().map(Some).collect(), callee, args: all, link });
        if !kept.is_empty() {
            self.push(Stmt::KeepAlive(kept));
        }
        dsts.into_iter().map(|v| self.var(v)).collect()
    }

    /// For functions that take pointers as uintptr: puts the operands of `uintptr(pointer)` among
    /// the arguments into variables, which must live until the call returns. Oracle:
    /// rewriteArgument in cmd/compile/internal/escape/call.go.
    fn keep_alive(&mut self, callee: &Callee, args: &mut [TE]) -> Vec<TE> {
        let mut kept = vec![];
        if !matches!(callee, Callee::Static(f) if self.links.keeping.contains(f)) {
            return kept;
        }
        let mut keep = |l: &mut Self, e: &mut TE| {
            if l.p.types.basic(e.ty) != Some(Basic::Uintptr) {
                return;
            }
            if let ExprKind::Convert(x) = &mut e.kind {
                if l.p.types.basic(x.ty) == Some(Basic::UnsafePointer) && !x.is_const() {
                    **x = l.temp((**x).clone());
                    kept.push((**x).clone());
                }
            }
        };
        for a in args {
            match &mut a.kind {
                ExprKind::SliceLit(_, v) => v.iter_mut().for_each(|x| keep(self, &mut x.1)),
                _ => keep(self, a),
            }
        }
        kept
    }

    /// Functions of internal/abi that only the compiler can implement.
    fn intrinsic(&mut self, fun: E, args: &'static [ast::Expr]) -> Option<TE> {
        let o = self.object(fun)?;
        let obj = self.c.obj(o);
        if !matches!(&*obj.name, "FuncPCABI0" | "FuncPCABIInternal") || self.c.package(obj.pkg).path != "internal/abi" {
            return None;
        }
        let f = self.expr(&args[0]);
        // A func value in an interface is taken out again.
        let f = match f.kind {
            ExprKind::ToIface(x) => *x,
            k => TE { kind: k, ..f },
        };
        Some(TE::new(Basic::Uintptr.ty(), ExprKind::CodePtr(Box::new(f))))
    }

    // ---- closures

    /// A name for a closure of the current function. Oracle: ir.closureName.
    /// Returns its symbol and its name.
    pub(crate) fn closure_name(&mut self, what: &'static str) -> (String, String) {
        let id = self.cur();
        let f = &self.p.funcs[id as usize];
        let suffix = match what {
            "func" if self.closure_counts.contains_key(&(id, "")) => ".".into(),
            "range" => "-range".into(),
            _ => format!(".{what}"),
        };
        let (symbol, name) = (f.symbol.clone(), f.name.clone());
        let kind = if what == "gowrap" { "deferwrap" } else { what };
        let n = self.closure_counts.entry((id, kind)).or_default();
        *n += 1;
        (format!("{symbol}{suffix}{n}"), format!("{name}{suffix}{n}"))
    }

    /// Builds a closure of type `t` from the statements `body` generates.
    /// It counts as a wrapper unless it is the body of a loop.
    pub(crate) fn closure(&mut self, t: Ty, what: &'static str, body: impl FnOnce(&mut Self, Vec<TE>)) -> TE {
        let Kind::Func(sig) = self.p.types.ukind(t).clone() else { unreachable!() };
        let (symbol, name) = self.closure_name(what);
        let f = self.new_func(&symbol, &name);
        self.p.funcs[f as usize].outer = Some(self.cur());
        if what != "range" {
            self.closure_counts.insert((f, ""), 0);
        }
        self.p.funcs[f as usize].pos = self.at;
        self.p.funcs[f as usize].end = self.at;
        self.p.funcs[f as usize].wrapper = what != "range";
        let (real, old) = (self.fx.last().unwrap().real, self.fx.last().unwrap().old_loops);
        self.enter(f, old);
        self.fx.last_mut().unwrap().real = real;
        let args = self.synthetic_signature(&sig);
        body(self, args);
        self.leave();
        self.closure_value(f, t)
    }
    pub(crate) fn closure_value(&self, f: FuncId, t: Ty) -> TE {
        let kind = if self.p.funcs[f as usize].captures.is_empty() { ExprKind::Func(f) } else { ExprKind::Closure(f) };
        TE::new(t, kind)
    }

    pub(crate) fn func_lit(&mut self, e: E, sig: &'static ast::FuncType, body: &'static ast::Block) -> TE {
        let t2t = self.tv(e).typ;
        let t = self.to_c(t2t);
        let (symbol, name) = self.closure_name("func");
        let f = self.new_func(&symbol, &name);
        self.p.funcs[f as usize].outer = Some(self.cur());
        self.closure_counts.insert((f, ""), 0);
        self.p.funcs[f as usize].pos = e.pos;
        self.p.funcs[f as usize].end = body.end;
        let old = self.fx.last().unwrap().old_loops;
        self.enter(f, old);
        let s = self.c.underlying(t2t);
        self.signature(None, sig, s);
        self.body(body);
        self.leave();
        self.closure_value(f, t)
    }

    /// Evaluates a callee and its first arguments so that they can be used later.
    fn freeze(&mut self, callee: Callee, args: Vec<TE>) -> (Callee, Vec<TE>) {
        let callee = match callee {
            Callee::Static(f) => Callee::Static(f),
            Callee::Value(e) | Callee::Known(_, e) => Callee::Value(self.temp(e)),
            Callee::Method(e, i) => Callee::Method(self.temp(e), i),
        };
        (callee, args.into_iter().map(|a| self.temp(a)).collect())
    }

    /// `x.M` as a value.
    pub(crate) fn method_value(&mut self, e: E, x: E, sel: &t2::Selection) -> TE {
        let t = self.func_type(e, e);
        let recv = self.expr(x);
        let name = self.obj_name(sel.obj);
        let (path, found, ..) = self.find(recv.ty, &name).unwrap_or_else(|| panic!("no method {name}"));
        let targs = self.instance_targs(e);
        let mut args = vec![];
        let takes_ptr = matches!(&found, Found::Method { named, index } if self.p.types.as_named(*named).unwrap().methods[*index].ptr_recv);
        let rt = if takes_ptr && !matches!(self.p.types.kind(recv.ty), Kind::Pointer(_)) { self.p.types.ptr(recv.ty) } else { recv.ty };
        let value_name = self.method_name(rt, &name) + "-fm";
        let callee = self.method_callee(recv, &path, &found, targs, &mut args);
        if let Callee::Method(x, _) = &callee {
            // A nil interface panics here, not at the call.
            let x = self.temp(x.clone());
            let Callee::Method(_, i) = callee else { unreachable!() };
            self.check_iface(&x);
            let c = self.closure(t, "bound", |l, p| {
                let x = l.reuse(x);
                l.forward(&Callee::Method(x.clone(), i));
                l.call_and_return(Callee::Method(x, i), p)
            });
            return self.named(c, value_name);
        }
        let (callee, bound) = self.freeze(callee, args);
        let c = self.closure(t, "bound", |l, p| {
            let args = bound.into_iter().map(|a| l.reuse(a)).chain(p).collect();
            l.forward(&callee);
            l.call_and_return(callee, args)
        });
        self.named(c, value_name)
    }
    /// The current function stands between a deferred call and `callee`: it passes the right to recover on.
    pub(crate) fn forward(&mut self, callee: &Callee) {
        let f = self.cur();
        match callee {
            Callee::Static(m) => self.p.funcs[f as usize].wrapper_of = Some(*m),
            c => self.push(Stmt::Forward { wrapper: f, callee: c.clone() }),
        }
    }
    /// Gives the function of a closure another name.
    fn named(&mut self, c: TE, name: String) -> TE {
        let (ExprKind::Func(f) | ExprKind::Closure(f)) = c.kind else { unreachable!() };
        self.p.funcs[f as usize].name = name;
        c
    }
    /// Oracle: ir.MethodSym.
    pub(crate) fn method_name(&self, t: Ty, method: &str) -> String {
        let method = method.rsplit('.').next().unwrap();
        match self.p.types.kind(t) {
            Kind::Pointer(_) => {
                let n = self.p.types.name(t);
                let at = n.find('[').unwrap_or(n.len());
                let pkg = n[..at].rfind('/').map_or(1, |i| i + 1);
                match n[pkg..at].find('.') {
                    Some(i) => format!("{}.(*{}).{method}", &n[1..pkg + i], &n[pkg + i + 1..]),
                    None => format!("({n}).{method}"),
                }
            }
            _ => format!("{}.{method}", self.p.types.name(t)),
        }
    }
    /// Panics with a nil dereference if the interface value is nil.
    fn check_iface(&mut self, x: &TE) {
        let p = self.p.types.ptr(Basic::Bool.ty());
        let fault = Stmt::Assign(None, TE::zero(p).deref(&self.p.types));
        let nil = TE::new(Basic::Bool.ty(), ExprKind::IsNil(Box::new(x.clone())));
        self.push(Stmt::If(nil, vec![fault], vec![]));
    }

    /// Refers to a frozen value from inside a closure, capturing its variable.
    pub(crate) fn reuse(&mut self, e: TE) -> TE {
        match e.kind {
            ExprKind::Var(v) => {
                let x = self.var(v);
                TE::new(e.ty, x.kind)
            }
            _ => e,
        }
    }
    fn reuse_callee(&mut self, c: Callee) -> Callee {
        match c {
            Callee::Static(f) => Callee::Static(f),
            Callee::Value(e) | Callee::Known(_, e) => Callee::Value(self.reuse(e)),
            Callee::Method(e, i) => Callee::Method(self.reuse(e), i),
        }
    }

    /// `T.M`: a function taking the receiver first.
    pub(crate) fn method_expr(&mut self, e: E, x: E, sel: &t2::Selection) -> TE {
        let mut t = self.func_type(e, e);
        let recv = self.type_of(x);
        if self.instance(e).is_some() {
            // Recorded without the receiver.
            let Kind::Func(mut s) = self.p.types.ukind(t).clone() else { unreachable!() };
            s.params.insert(0, recv);
            t = self.p.types.mk(Kind::Func(s));
        }
        let name = self.obj_name(sel.obj);
        let targs = self.instance_targs(e);
        if targs.is_empty() {
            let Kind::Func(mut s) = self.p.types.ukind(t).clone() else { unreachable!() };
            s.params.remove(0);
            // reflect must find the same function in the type.
            return TE::new(t, ExprKind::Func(self.direct_method(recv, &name, &s)));
        }
        // The instance of a generic method will do if it is declared with this receiver.
        if let Some((path, Found::Method { named, index }, ..)) = self.find(recv, &name) {
            let is_ptr = self.p.types.kind(recv) == &Kind::Pointer(named);
            let ptr_recv = self.p.types.as_named(named).unwrap().methods[index].ptr_recv;
            if path.is_empty() && is_ptr == ptr_recv {
                let mut all = self.targs_of(named);
                all.extend(targs);
                let decl = self.method_decl(named, index);
                return TE::new(t, ExprKind::Func(self.func_instance(decl, all)));
            }
        }
        let expr_name = self.method_name(recv, &name);
        let c = self.closure(t, "mexpr", |l, mut p| {
            let r = p.remove(0);
            let r = TE::new(recv, r.kind);
            let (path, found, ..) = l.find(recv, &name).unwrap_or_else(|| panic!("no method {name}"));
            let callee = l.method_callee(r, &path, &found, targs, &mut p);
            l.call_and_return(callee, p)
        });
        self.named(c, expr_name)
    }

    // ---- go and defer

    fn thunk_type(&mut self) -> Ty {
        self.p.types.mk(Kind::Func(Sig { params: vec![], results: vec![], variadic: false }))
    }

    /// The closure run by `go f(x)` or `defer f(x)`: operands are evaluated
    /// now. Returns whether it is the called function itself.
    pub(crate) fn thunk(&mut self, e: E, defer: bool) -> (TE, bool) {
        let e = unparen(e);
        let A::Call { fun, args, spread } = &e.kind else { unreachable!() };
        let tt = self.thunk_type();
        if let Some(b) = self.builtin_of(fun) {
            let vals = self.builtin_args(b, args);
            let vals: Vec<_> = vals.into_iter().map(|v| self.temp(v)).collect();
            let c = self.closure(tt, if defer { "deferwrap" } else { "gowrap" }, |l, _| {
                let vals = vals.into_iter().map(|v| l.reuse(v)).collect();
                l.builtin_apply(b, vals, None);
                l.push(Stmt::Return);
            });
            return (c, false);
        }
        let sig = self.call_sig(fun);
        if matches!(unparen(fun).kind, A::FuncLit { .. }) && sig.params.is_empty() && sig.results.is_empty() {
            let f = self.expr(fun);
            return (f, true);
        }
        let mut all = vec![];
        let callee = self.callee(fun, &mut all);
        all.extend(self.args(&sig, args, *spread));
        let kept = self.keep_alive(&callee, &mut all);
        let (callee, vals) = self.freeze(callee, all);
        let link = self.call_link(fun);
        if let Callee::Method(x, _) = &callee {
            self.check_iface(x); // the method is looked up now
        }
        if let (Callee::Value(f), false) = (&callee, defer) {
            // The runtime reports this one as an error of the go statement.
            let nil = TE::new(Basic::Bool.ty(), ExprKind::IsNil(Box::new(f.clone())));
            self.push(Stmt::If(nil, vec![Stmt::Go(TE::zero(tt))], vec![]));
        }
        let c = self.closure(tt, if defer { "deferwrap" } else { "gowrap" }, |l, _| {
            let args = vals.into_iter().map(|v| l.reuse(v)).collect();
            let callee = l.reuse_callee(callee);
            if defer {
                l.push(Stmt::DeferCallee(callee.clone()));
            }
            let dsts = sig.results.iter().map(|_| None).collect();
            l.push(Stmt::Call { dsts, callee, args, link });
            if !kept.is_empty() {
                let kept = kept.into_iter().map(|v| l.reuse(v)).collect();
                l.push(Stmt::KeepAlive(kept));
            }
            l.push(Stmt::Return);
        });
        (c, false)
    }

    /// The variable holding the defer frame of the source-level function.
    pub(crate) fn frame(&mut self) -> VarId {
        let f = self.fx[self.fx.last().unwrap().real].id;
        if let Some(v) = self.p.funcs[f as usize].frame {
            return v;
        }
        let v = self.real_var(f);
        self.p.funcs[f as usize].frame = Some(v);
        v
    }
    pub(crate) fn token(&mut self) -> VarId {
        let f = self.fx[self.fx.last().unwrap().real].id;
        if let Some(v) = self.p.funcs[f as usize].token {
            return v;
        }
        let v = self.real_var(f);
        self.p.funcs[f as usize].token = Some(v);
        v
    }
    /// A hidden pointer variable of function `f`, set by its prologue.
    fn real_var(&mut self, f: FuncId) -> VarId {
        let v = self.new_var(".hidden", Basic::UnsafePointer.ty());
        self.p.vars[v as usize].owner = f;
        v
    }
}
