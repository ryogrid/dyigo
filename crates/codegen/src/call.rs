//! Calls, method selection, go and defer, builtins.

use crate::{Gen, VarLoc};
use dyigo_syntax::{ast::*, parser::unparen};
use dyigo_types::check::Builtin;
use dyigo_types::*;

/// A call in preparation: code and context pointers, and the arguments so far
/// (initially the receiver of a method).
pub(crate) struct Callee {
    pub code: String,
    pub ctx: String,
    pub args: Vec<String>,
    pub tys: Vec<Ty>,
}

impl Gen {
    fn raw_call(&mut self, c: &Callee, results: &[Ty]) -> String {
        let a: Vec<_> = c.tys.iter().zip(&c.args).map(|(t, v)| format!(", {} {v}", self.llparam(*t))).collect();
        let ret = self.llty_results(results);
        let s = format!("call {ret} {}(ptr nest {}{})", c.code, c.ctx, a.concat());
        if results.is_empty() {
            self.emit(&s);
            return String::new();
        }
        self.val(&s)
    }
    /// Calls and returns the result list.
    fn call_results(&mut self, c: &Callee, results: &[Ty]) -> Vec<String> {
        let r = self.raw_call(c, results);
        match results {
            [] => vec![],
            [t] => vec![self.from_first_class(*t, &r)],
            _ => {
                let ll = self.llty_results(results);
                let mut out = vec![];
                for (i, t) in results.iter().enumerate() {
                    let v = self.extract(&ll, &r, i);
                    out.push(self.from_first_class(*t, &v));
                }
                out
            }
        }
    }
    /// Calls and returns the results from the current function.
    pub(crate) fn forward(&mut self, c: &Callee, results: &[Ty]) {
        let r = self.raw_call(c, results);
        if results.is_empty() {
            self.term("ret void");
        } else {
            let ll = self.llty_results(results);
            self.term(&format!("ret {ll} {r}"));
        }
    }

    /// Follows embedded fields from a value (or address) to the receiver and
    /// finds the code of the selected method.
    pub(crate) fn method_target(&mut self, v: &str, t: Ty, addr: Option<String>, sel: &Selection) -> Callee {
        let (v, t, addr) = self.walk(v, t, addr, &sel.path);
        match &sel.kind {
            SelKind::Method { obj, ptr_recv } => {
                let ObjKind::Func(i) = self.info.objs[*obj as usize].kind else { unreachable!() };
                let f = self.info.funcs[i as usize].clone();
                let rt = f.recv.unwrap();
                let is_ptr = matches!(self.info.types.kind(t), Kind::Pointer(_));
                // A receiver reached through embedding may only have an address.
                let v = if v.is_empty() && (is_ptr || !*ptr_recv) { self.load(t, addr.as_ref().unwrap()) } else { v };
                let recv = match (*ptr_recv, is_ptr) {
                    (true, true) | (false, false) => v,
                    (true, false) => addr.expect("receiver is addressable"),
                    (false, true) => {
                        self.nil_check(&v);
                        self.load(rt, &v)
                    }
                };
                Callee { code: format!("@{:?}", f.symbol), ctx: "null".into(), args: vec![recv], tys: vec![rt] }
            }
            SelKind::Interface { index } => {
                let v = if v.is_empty() { self.load(t, &addr.unwrap()) } else { v };
                let (itab, data) = self.parts(t, &v);
                self.nil_check(&itab);
                let slot = self.offset(&itab, 8 + 8 * *index as u64);
                let code = self.val(&format!("load ptr, ptr {slot}"));
                Callee { code, ctx: "null".into(), args: vec![data], tys: vec![Basic::UnsafePointer.ty()] }
            }
            _ => unreachable!(),
        }
    }

    /// Selects embedded fields. The result is a value, or (if the value is the
    /// empty string) an address.
    pub(crate) fn walk(&mut self, v: &str, t: Ty, addr: Option<String>, path: &[usize]) -> (String, Ty, Option<String>) {
        let (mut v, mut t, mut addr) = (v.to_string(), t, addr);
        for i in path {
            if let Some(e) = self.info.types.elem_of_ptr(t) {
                if v.is_empty() {
                    v = self.load(t, &addr.unwrap());
                }
                self.nil_check(&v);
                (addr, t, v) = (Some(v), e, String::new());
            }
            let Kind::Struct(f) = self.info.types.ukind(t) else { unreachable!() };
            let ft = f[*i].ty;
            let off = self.info.types.struct_layout(t).0[*i];
            if let Some(a) = addr {
                addr = Some(self.offset(&a, off));
                v = String::new();
            } else if self.big(t) {
                let a = self.offset(&v, off);
                v = self.load(ft, &a);
            } else {
                let ll = self.llty(t);
                v = self.extract(&ll, &v, *i);
            }
            t = ft;
        }
        (v, t, addr)
    }

    /// The method or function a call expression names statically, if any.
    fn static_callee(&mut self, fun: &Expr) -> Option<Callee> {
        match &fun.kind {
            ExprKind::Ident(_) => {
                let ObjKind::Func(i) = self.info.objs[self.info.uses[&fun.id] as usize].kind else { return None };
                let code = format!("@{:?}", self.info.funcs[i as usize].symbol);
                Some(Callee { code, ctx: "null".into(), args: vec![], tys: vec![] })
            }
            ExprKind::Selector(x, _) => {
                let sel = self.info.selections.get(&fun.id).cloned()?;
                if !matches!(sel.kind, SelKind::Method { .. } | SelKind::Interface { .. }) {
                    return None;
                }
                let (v, t, addr) = self.operand(x);
                Some(self.method_target(&v, t, addr, &sel))
            }
            _ => None,
        }
    }
    fn callee(&mut self, fun: &Expr) -> Callee {
        let fun = unparen(fun);
        if let Some(c) = self.static_callee(fun) {
            return c;
        }
        let f = self.expr(fun);
        self.nil_check(&f);
        let code = self.val(&format!("load ptr, ptr {f}"));
        Callee { code, ctx: f, args: vec![], tys: vec![] }
    }

    /// An operand as address if addressable, else as value.
    pub(crate) fn operand(&mut self, x: &Expr) -> (String, Ty, Option<String>) {
        let tv = self.info.tv[&x.id].clone();
        if tv.mode == Mode::Var && self.info.types.elem_of_ptr(tv.ty).is_none() {
            if let Some(VarLoc::Stack { volatile: true, .. }) = self.simple_var(x) {
                return (self.expr(x), tv.ty, None);
            }
            let a = self.addr(x);
            return (String::new(), tv.ty, Some(a));
        }
        (self.expr(x), tv.ty, None)
    }

    /// Evaluates call arguments, packing variadic ones.
    fn args(&mut self, sig: &Sig, args: &[Expr], spread: bool) -> Vec<String> {
        let mut vals: Vec<(String, Ty)> = vec![];
        let tuple = args.len() == 1 && matches!(self.info.types.kind(self.info.tv[&args[0].id].ty), Kind::Tuple(_));
        if tuple {
            vals = self.multi(&args[0], 0);
        } else {
            for (i, a) in args.iter().enumerate() {
                let fixed = i < sig.params.len() - sig.variadic as usize || spread;
                let t = if fixed { sig.params[i] } else { self.elem(*sig.params.last().unwrap()) };
                vals.push((self.expr_as(a, t), t));
            }
        }
        let rest = if sig.variadic && !spread { vals.split_off(sig.params.len() - 1) } else { vec![] };
        let mut out: Vec<_> = vals.into_iter().zip(&sig.params).map(|((v, t), p)| self.convert(&v, t, *p)).collect();
        if !sig.variadic || spread {
            return out;
        }
        if rest.is_empty() {
            out.push("zeroinitializer".into());
            return out;
        }
        let et = self.elem(*sig.params.last().unwrap());
        let at = self.info.types.mk(Kind::Array(rest.len() as i64, et));
        let p = self.new_object(at);
        let size = self.info.types.size_align(et).0;
        for (i, (v, t)) in rest.iter().enumerate() {
            let v = self.convert(v, *t, et);
            let a = self.offset(&p, i as u64 * size);
            self.store(et, &v, &a);
        }
        let n = rest.len().to_string();
        out.push(self.aggregate("{ptr, i64, i64}", &[("ptr", &p), ("i64", &n), ("i64", &n)]));
        out
    }

    pub(crate) fn elem(&self, t: Ty) -> Ty {
        match self.info.types.ukind(t) {
            Kind::Slice(e) | Kind::Array(_, e) | Kind::Chan(_, e) | Kind::Pointer(e) | Kind::Map(_, e) => *e,
            _ => unreachable!(),
        }
    }

    pub(crate) fn call(&mut self, e: &Expr) -> Vec<String> {
        let ExprKind::Call { fun, args, spread } = &e.kind else { unreachable!() };
        let tv = self.info.tv[&fun.id].clone();
        match tv.mode {
            Mode::Type => {
                let (v, from) = self.conv_operand(&args[0]);
                return vec![self.conversion(&v, from, tv.ty)];
            }
            Mode::Builtin(b) => {
                let r = self.builtin(e, b, args, *spread);
                return if r.is_empty() { vec![] } else { vec![r] };
            }
            _ => {}
        }
        let Kind::Func(sig) = self.info.types.ukind(tv.ty).clone() else { unreachable!() };
        let mut c = self.callee(fun);
        c.args.extend(self.args(&sig, args, *spread));
        c.tys.extend(&sig.params);
        self.call_results(&c, &sig.results)
    }

    /// `x.M` as a value: a closure over the receiver.
    pub(crate) fn method_value(&mut self, e: &Expr, x: &Expr, sel: &Selection) -> String {
        let t = self.info.tv[&e.id].ty;
        let Kind::Func(sig) = self.info.types.ukind(t).clone() else { unreachable!() };
        let (v, xt, addr) = self.operand(x);
        let c = self.method_target(&v, xt, addr, sel);
        let (env, offs) = self.make_env(&c);
        let symbol = self.fresh("bound");
        self.emit(&format!("store ptr {symbol}, ptr {env}"));
        self.synth(&symbol, &sig.params, &sig.results, |g| {
            let mut c = g.read_env(&c.tys, &offs);
            c.args.extend((0..sig.params.len()).map(|i| format!("%p{i}")));
            c.tys.extend(&sig.params);
            g.forward(&c, &sig.results);
        });
        env
    }

    /// `T.M`: a function taking the receiver first.
    pub(crate) fn method_expr(&mut self, e: &Expr, name: &str) -> String {
        let t = self.info.tv[&e.id].ty;
        let Kind::Func(sig) = self.info.types.ukind(t).clone() else { unreachable!() };
        let recv = sig.params[0];
        let symbol = self.fresh("mexpr");
        self.synth(&symbol, &sig.params, &sig.results, |g| {
            let (sel, ..) = g.info.find(recv, name).unwrap();
            let mut c = g.method_target("%p0", recv, None, &sel);
            c.args.extend((1..sig.params.len()).map(|i| format!("%p{i}")));
            c.tys.extend(&sig.params[1..]);
            g.forward(&c, &sig.results);
        });
        self.closure(&symbol, &[])
    }

    /// Stores a prepared call in a heap object {thunk, code, ctx, args...}. The
    /// caller fills in the thunk.
    fn make_env(&mut self, c: &Callee) -> (String, Vec<u64>) {
        let (mut off, mut offs) = (24u64, vec![]);
        for t in &c.tys {
            let (s, a) = self.info.types.size_align(*t);
            off = off.next_multiple_of(a);
            offs.push(off);
            off += s;
        }
        let env = self.val(&format!("call ptr @rt_alloc(i64 {off}, i8 zeroext 0)"));
        for (o, v) in [(8, &c.code), (16, &c.ctx)] {
            let a = self.offset(&env, o);
            self.emit(&format!("store ptr {v}, ptr {a}"));
        }
        for ((v, t), o) in c.args.iter().zip(&c.tys).zip(&offs) {
            let a = self.offset(&env, *o);
            self.store(*t, v, &a);
        }
        (env, offs)
    }
    /// Inverse of `make_env`, inside the thunk.
    fn read_env(&mut self, tys: &[Ty], offs: &[u64]) -> Callee {
        let up = Basic::UnsafePointer.ty();
        let a = self.offset("%ctx", 8);
        let code = self.load(up, &a);
        let a = self.offset("%ctx", 16);
        let ctx = self.load(up, &a);
        let mut args = vec![];
        for (t, o) in tys.iter().zip(offs) {
            let a = self.offset("%ctx", *o);
            args.push(self.load(*t, &a));
        }
        Callee { code, ctx, args, tys: tys.to_vec() }
    }

    /// `go f(x)` and `defer f(x)`: evaluates the operands now and returns a
    /// closure without parameters, and whether it is the function itself.
    pub(crate) fn thunk(&mut self, e: &Expr, defer: bool) -> (String, bool) {
        let ExprKind::Call { fun, args, spread } = &e.kind else { unreachable!() };
        let tv = self.info.tv[&fun.id].clone();
        if let Mode::Builtin(b) = tv.mode {
            return (self.builtin_thunk(b, args), false);
        }
        let Kind::Func(sig) = self.info.types.ukind(tv.ty).clone() else { unreachable!() };
        let literal = matches!(unparen(fun).kind, ExprKind::FuncLit { .. });
        if literal && sig.params.is_empty() && sig.results.is_empty() {
            return (self.expr(fun), true);
        }
        let (mut c, dynamic) = match self.static_callee(unparen(fun)) {
            Some(c) => (c, false),
            // A nil func value panics when the deferred call runs, not here.
            None => (Callee { code: "null".into(), ctx: self.expr(fun), args: vec![], tys: vec![] }, true),
        };
        c.args.extend(self.args(&sig, args, *spread));
        c.tys.extend(&sig.params);
        if c.ctx == "zeroinitializer" {
            c.ctx = "null".into();
        }
        let (env, offs) = self.make_env(&c);
        let symbol = self.fresh("thunk");
        self.emit(&format!("store ptr {symbol}, ptr {env}"));
        self.synth(&symbol, &[], &[], |g| {
            let mut c = g.read_env(&c.tys, &offs);
            if dynamic {
                g.nil_check(&c.ctx);
                c.code = g.val(&format!("load ptr, ptr {}", c.ctx));
            }
            if defer {
                g.emit(&format!("call void @rt_defer_callee(ptr {})", c.code));
            }
            g.raw_call(&c, &sig.results);
        });
        (env, false)
    }

    /// Evaluates the operands of a builtin called as a statement.
    fn builtin_operands(&mut self, b: Builtin, args: &[Expr]) -> (Vec<String>, Vec<Ty>) {
        let (mut vals, mut tys) = (vec![], vec![]);
        if args.len() == 1 && matches!(self.info.types.kind(self.info.tv[&args[0].id].ty), Kind::Tuple(_)) {
            return self.multi(&args[0], 0).into_iter().unzip();
        }
        for (i, a) in args.iter().enumerate() {
            let t = match b {
                Builtin::Panic => ANY,
                Builtin::Delete if i == 1 => {
                    let Kind::Map(k, _) = *self.info.types.ukind(tys[0]) else { unreachable!() };
                    k
                }
                _ => self.info.types.default_type(self.info.tv[&a.id].ty),
            };
            vals.push(self.expr_as(a, t));
            tys.push(t);
        }
        (vals, tys)
    }

    fn builtin_thunk(&mut self, b: Builtin, args: &[Expr]) -> String {
        let (vals, tys) = self.builtin_operands(b, args);
        // `defer recover()` acts for the function containing it.
        let token = self.f.token.clone().unwrap_or("null".into());
        let c = Callee { code: "null".into(), ctx: token, args: vals, tys };
        let (env, offs) = self.make_env(&c);
        let symbol = self.fresh("thunk");
        self.emit(&format!("store ptr {symbol}, ptr {env}"));
        self.synth(&symbol, &[], &[], |g| {
            let c = g.read_env(&c.tys, &offs);
            g.f.token = Some(c.ctx);
            g.builtin_stmt(b, &c.args, &c.tys);
        });
        env
    }

    /// Builtins without a needed result, on evaluated operands.
    fn builtin_stmt(&mut self, b: Builtin, v: &[String], t: &[Ty]) {
        match b {
            Builtin::Panic => {
                let (w, d) = self.parts(ANY, &v[0]);
                self.emit(&format!("call void @rt_panic(ptr {w}, ptr {d})"));
                self.term("unreachable");
            }
            Builtin::Print | Builtin::Println => {
                for i in 0..v.len() {
                    if i > 0 && b == Builtin::Println {
                        self.print_text(b" ");
                    }
                    self.print(&v[i], t[i]);
                }
                if b == Builtin::Println {
                    self.print_text(b"\n");
                }
            }
            Builtin::Close => self.emit(&format!("call void @rt_close(ptr {})", v[0])),
            Builtin::Delete => {
                let Kind::Map(k, _) = *self.info.types.ukind(t[0]) else { unreachable!() };
                let (rt, kp) = (self.rtype(t[0]), self.spill(k, &v[1]));
                self.emit(&format!("call void @rt_mapdelete(ptr {rt}, ptr {}, ptr {kp})", v[0]));
            }
            Builtin::Clear => match *self.info.types.ukind(t[0]) {
                Kind::Slice(e) => {
                    let (p, n) = self.parts(t[0], &v[0]);
                    let size = self.info.types.size_align(e).0;
                    let bytes = self.val(&format!("mul i64 {n}, {size}"));
                    self.emit(&format!("call void @llvm.memset.p0.i64(ptr {p}, i8 0, i64 {bytes}, i1 false)"));
                }
                _ => self.emit(&format!("call void @rt_mapclear(ptr {})", v[0])),
            },
            Builtin::Copy => {
                self.copy(&v[0], t[0], &v[1], t[1]);
            }
            Builtin::Recover => {
                self.recover();
            }
            _ => unreachable!(),
        }
    }

    fn recover(&mut self) -> String {
        match self.f.token.clone() {
            Some(t) => self.val(&format!("call {{ptr, ptr}} @rt_recover(ptr {t})")),
            None => "zeroinitializer".into(),
        }
    }

    fn copy(&mut self, d: &str, dt: Ty, s: &str, st: Ty) -> String {
        let size = self.info.types.size_align(self.elem(dt)).0;
        let ((dp, dn), (sp, sn)) = (self.parts(dt, d), self.parts(st, s));
        self.val(&format!("call i64 @rt_copy(ptr {dp}, i64 {dn}, ptr {sp}, i64 {sn}, i64 {size})"))
    }

    fn print_text(&mut self, s: &[u8]) {
        let p = self.bytes(s);
        self.emit(&format!("call void @rt_print_string(ptr {p}, i64 {})", s.len()));
    }
    fn print(&mut self, v: &str, t: Ty) {
        let types = &self.info.types;
        match types.ukind(t) {
            Kind::Basic(Basic::Bool) => self.emit(&format!("call void @rt_print_bool(i8 zeroext {v})")),
            Kind::Basic(Basic::String) => {
                let (p, n) = self.parts(t, v);
                self.emit(&format!("call void @rt_print_string(ptr {p}, i64 {n})"));
            }
            Kind::Basic(Basic::Float32) => self.emit(&format!("call void @rt_print_float32(float {v})")),
            Kind::Basic(Basic::Float64) => self.emit(&format!("call void @rt_print_float(double {v})")),
            Kind::Basic(b) if b.int_info().is_some() => {
                let f = if types.is_unsigned(t) { "uint" } else { "int" };
                let v = self.extend(v, t);
                self.emit(&format!("call void @rt_print_{f}(i64 {v})"));
            }
            Kind::Slice(_) => {
                let (p, n) = self.parts(t, v);
                let c = self.extract("{ptr, i64, i64}", v, 2);
                self.emit(&format!("call void @rt_print_slice(ptr {p}, i64 {n}, i64 {c})"));
            }
            Kind::Interface(_) => {
                let (a, b) = self.parts(t, v);
                self.emit(&format!("call void @rt_print_iface(ptr {a}, ptr {b})"));
            }
            _ => self.emit(&format!("call void @rt_print_ptr(ptr {v})")),
        }
    }

    fn size_arg(&mut self, a: &Expr) -> String {
        let (v, t) = self.expr_tv(a);
        self.extend(&v, t)
    }

    fn builtin(&mut self, e: &Expr, b: Builtin, args: &[Expr], spread: bool) -> String {
        let rt = self.info.tv[&e.id].ty;
        match b {
            Builtin::Len | Builtin::Cap => {
                let (v, t) = self.expr_tv(&args[0]);
                match *self.info.types.ukind(t) {
                    Kind::Slice(_) if b == Builtin::Cap => self.extract("{ptr, i64, i64}", &v, 2),
                    Kind::Slice(_) | Kind::Basic(_) => self.parts(t, &v).1,
                    Kind::Chan(..) => {
                        let f = if b == Builtin::Len { "len" } else { "cap" };
                        self.val(&format!("call i64 @rt_chan{f}(ptr {v})"))
                    }
                    Kind::Map(..) => {
                        // The count is the first word of the map.
                        let (l, d) = (self.new_label("len"), self.new_label("done"));
                        let c = self.val(&format!("icmp eq ptr {v}, null"));
                        let from = self.f.block.clone();
                        self.cond_br(&c, &d, &l);
                        self.label(&l);
                        let n = self.val(&format!("load i64, ptr {v}"));
                        self.label(&d);
                        self.val(&format!("phi i64 [0, %{from}], [{n}, %{l}]"))
                    }
                    Kind::Array(n, _) => n.to_string(),
                    Kind::Pointer(p) => {
                        let Kind::Array(n, _) = self.info.types.ukind(p) else { unreachable!() };
                        n.to_string()
                    }
                    _ => unreachable!(),
                }
            }
            Builtin::Append => self.append(args, spread, rt),
            Builtin::Make => {
                let n = args.get(1).map(|a| self.size_arg(a));
                match *self.info.types.ukind(rt) {
                    Kind::Slice(el) => {
                        let n = n.unwrap();
                        let c = args.get(2).map_or(n.clone(), |a| self.size_arg(a));
                        let (r, out) = (self.rtype(el), self.alloca(rt));
                        self.emit(&format!("call void @rt_makeslice(ptr {out}, ptr {r}, i64 {n}, i64 {c})"));
                        self.load(rt, &out)
                    }
                    Kind::Map(..) => {
                        let r = self.rtype(rt);
                        self.val(&format!("call ptr @rt_makemap(ptr {r}, i64 {})", n.unwrap_or("0".into())))
                    }
                    Kind::Chan(_, el) => {
                        let r = self.rtype(el);
                        self.val(&format!("call ptr @rt_makechan(ptr {r}, i64 {})", n.unwrap_or("0".into())))
                    }
                    _ => unreachable!(),
                }
            }
            Builtin::New => {
                let t = self.elem(rt);
                let init = (self.info.tv[&args[0].id].mode != Mode::Type).then(|| self.expr_as(&args[0], t));
                let p = self.new_object(t);
                if let Some(v) = init {
                    self.store(t, &v, &p);
                }
                p
            }
            Builtin::Max | Builtin::Min => {
                let max = b == Builtin::Max;
                let ll = self.llty(rt);
                let mut acc = self.expr_as(&args[0], rt);
                for a in &args[1..] {
                    let v = self.expr_as(a, rt);
                    acc = if self.info.types.is_float(rt) {
                        let s = if ll == "float" { "f32" } else { "f64" };
                        let f = if max { "maximum" } else { "minimum" };
                        self.val(&format!("call {ll} @llvm.{f}.{s}({ll} {acc}, {ll} {v})"))
                    } else {
                        let c = self.compare(if max { BinOp::Gt } else { BinOp::Lt }, &v, rt, &acc, rt);
                        self.val(&format!("select i1 {c}, {ll} {v}, {ll} {acc}"))
                    };
                }
                acc
            }
            Builtin::Recover => self.recover(),
            Builtin::Copy => {
                let ((d, dt), (s, st)) = (self.expr_tv(&args[0]), self.expr_tv(&args[1]));
                self.copy(&d, dt, &s, st)
            }
            _ => {
                let (vals, tys) = self.builtin_operands(b, args);
                self.builtin_stmt(b, &vals, &tys);
                String::new()
            }
        }
    }

    fn append(&mut self, args: &[Expr], spread: bool, t: Ty) -> String {
        let ll = "{ptr, i64, i64}";
        let s = self.expr(&args[0]);
        let el = self.elem(t);
        let size = self.info.types.size_align(el).0;
        let mut vals = vec![];
        let mut src = None;
        let extra = if spread {
            let (v, st) = self.expr_tv(&args[1]);
            let (p, n) = self.parts(st, &v);
            src = Some(p);
            n
        } else {
            vals = args[1..].iter().map(|a| self.expr_as(a, el)).collect();
            vals.len().to_string()
        };
        let slot = self.alloca(t);
        self.store(t, &s, &slot);
        let (len, cap) = (self.extract(ll, &s, 1), self.extract(ll, &s, 2));
        let need = self.val(&format!("add i64 {len}, {extra}"));
        let c = self.val(&format!("icmp ugt i64 {need}, {cap}"));
        let (grow, ok) = (self.new_label("grow"), self.new_label("ok"));
        self.cond_br(&c, &grow, &ok);
        self.label(&grow);
        let rt = self.rtype(el);
        self.emit(&format!("call void @rt_growslice(ptr {slot}, ptr {rt}, i64 {extra})"));
        self.label(&ok);
        let p = self.val(&format!("load ptr, ptr {slot}"));
        let off = self.val(&format!("mul i64 {len}, {size}"));
        let dst = self.val(&format!("getelementptr i8, ptr {p}, i64 {off}"));
        if let Some(src) = src {
            let n = self.val(&format!("mul i64 {extra}, {size}"));
            self.emit(&format!("call void @llvm.memmove.p0.p0.i64(ptr {dst}, ptr {src}, i64 {n}, i1 false)"));
        }
        for (i, v) in vals.iter().enumerate() {
            let a = self.offset(&dst, i as u64 * size);
            self.store(el, v, &a);
        }
        let l = self.offset(&slot, 8);
        self.emit(&format!("store i64 {need}, ptr {l}"));
        self.load(t, &slot)
    }
}
