//! Statements.

use crate::{null, Emit};
use dyigo_tir::*;

const SLICE: &str = "{ptr, i64, i64}";

impl Emit {
    pub(crate) fn stmts(&mut self, v: &[Stmt]) {
        for s in v {
            self.stmt(s);
        }
    }

    /// Code and context pointers of a callee, and the receiver word of an
    /// interface method.
    fn callee(&mut self, c: &Callee) -> (String, String, Option<String>) {
        match c {
            Callee::Static(f) => (self.symbol(*f), "null".into(), None),
            Callee::Value(e) => {
                if let ExprKind::Func(f) = e.kind {
                    return (self.symbol(f), "null".into(), None);
                }
                let f = self.expr(e);
                self.nil_check(&f);
                let f = null(&f).to_string();
                (self.val(&format!("load ptr, ptr {f}")), f, None)
            }
            Callee::Method(e, i) => {
                let v = self.expr(e);
                let (itab, data) = self.parts(e.ty, &v);
                self.nil_check(&itab);
                let slot = self.offset(&itab, 24 + 8 * *i as u64);
                (self.val(&format!("load ptr, ptr {slot}")), "null".into(), Some(data))
            }
        }
    }

    fn call(&mut self, s: *const Stmt, dsts: &[Option<VarId>], callee: &Callee, args: &[Expr]) {
        let results = match callee {
            // As the caller declares them: for a function found by its linkname that can be
            // uintptr instead of a pointer.
            Callee::Static(f) => {
                let own = self.results[*f as usize].iter().zip(dsts);
                own.map(|(t, d)| d.map_or(*t, |v| self.p.vars[v as usize].ty)).collect()
            }
            Callee::Value(e) => match self.p.types.ukind(e.ty) {
                Kind::Func(s) => s.results.clone(),
                k => unreachable!("call of {k:?}"),
            },
            Callee::Method(e, i) => {
                let Kind::Interface(m) = self.p.types.ukind(e.ty) else { unreachable!() };
                let Kind::Func(s) = self.p.types.ukind(m[*i].1) else { unreachable!() };
                s.results.clone()
            }
        };
        // Arguments are evaluated before the callee is checked for nil.
        let runtime = matches!(callee, Callee::Static(f) if self.p.funcs[*f as usize].symbol.starts_with("rt_"));
        let mut list = vec![];
        for a in args {
            let v = self.expr(a);
            // C functions expect extended arguments.
            let ext = match self.p.types.size_align(a.ty).0 {
                1 | 2 if runtime => if self.p.types.is_unsigned(a.ty) || self.p.types.basic(a.ty) == Some(Basic::Bool) { " zeroext" } else { " signext" },
                _ => "",
            };
            list.push(format!(", {}{ext} {}", self.llparam(a.ty), v));
        }
        let (code, ctx, recv) = self.callee(callee);
        if let Some(r) = recv {
            list.insert(0, format!(", ptr {r}"));
        }
        self.clear_dead(s);
        let ret = self.llty_results(&results);
        let s = format!("call {ret} {code}(ptr nest {ctx}{})", list.concat());
        match &results[..] {
            [] => self.emit(&s),
            [t] => {
                let v = self.val(&s);
                let v = self.from_first_class(*t, &v);
                self.set_dst(dsts[0], &v);
            }
            _ => {
                let r = self.val(&s);
                for (i, t) in results.iter().enumerate() {
                    if dsts[i].is_some() {
                        let v = self.extract(&ret, &r, i);
                        let v = self.from_first_class(*t, &v);
                        self.set_dst(dsts[i], &v);
                    }
                }
            }
        }
    }

    /// The descriptor of the map type and the address of a key.
    fn map_key(&mut self, map: &Expr, key: &Expr) -> (String, String, String) {
        let m = self.expr(map);
        let k = self.expr(key);
        let kp = self.spill(key.ty, &k);
        (self.rtype(map.ty), null(&m).to_string(), kp)
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::At(pos) => {
                self.set_pos(*pos);
            }
            Stmt::Declare(v, e) => {
                let x = self.expr(e);
                self.declare(*v, &x);
            }
            Stmt::Assign(None, e) => {
                self.expr(e);
            }
            Stmt::Assign(Some(p), e) => {
                let v = self.expr(e);
                let a = self.addr(p);
                let volatile = self.is_volatile(p);
                self.store_volatile(p.ty, &v, &a, volatile);
            }
            Stmt::Call { dsts, callee, args } => self.call(s, dsts, callee, args),
            Stmt::If(c, a, b) => {
                let c = self.cond(c);
                let (t, f, end) = (self.new_label("then"), self.new_label("else"), self.new_label("endif"));
                self.cond_br(&c, &t, if b.is_empty() { &end } else { &f });
                self.label(&t);
                self.stmts(a);
                if !b.is_empty() {
                    if !self.f.terminated {
                        self.br(&end);
                    }
                    self.label(&f);
                    self.stmts(b);
                }
                self.label(&end);
            }
            Stmt::Loop { label, body, post } => {
                let top = format!("L{label}.top");
                self.label(&top);
                self.stmts(body);
                self.label(&format!("L{label}.cont"));
                self.stmts(post);
                self.br(&top);
                self.label(&format!("L{label}.brk"));
            }
            Stmt::Block { label, body } => {
                self.stmts(body);
                self.label(&format!("L{label}.brk"));
            }
            Stmt::Break(l) => self.br(&format!("L{l}.brk")),
            Stmt::Continue(l) => self.br(&format!("L{l}.cont")),
            Stmt::Label(l) => self.label(&format!("L{l}.go")),
            Stmt::Goto(l) => self.br(&format!("L{l}.go")),
            Stmt::Return => self.br(if self.f.has_frame { "deferreturn" } else { "return" }),
            Stmt::Defer { frame, closure, direct } => {
                let c = self.expr(closure);
                let f = self.load_var(*frame);
                self.emit(&format!("call void @rt_defer(ptr {f}, ptr {}, i8 zeroext {})", null(&c), *direct as u8));
            }
            Stmt::DeferCallee(c) => {
                let (code, ..) = self.callee(c);
                self.emit(&format!("call void @rt_defer_callee(ptr {code})"));
            }
            Stmt::Go(c) => {
                let c = self.expr(c);
                self.emit(&format!("call void @rt_go(ptr {})", null(&c)));
            }
            Stmt::Recover { dst, token } => {
                let t = token.map_or("null".into(), |t| self.load_var(t));
                let v = self.val(&format!("call {{ptr, ptr}} @rt_recover(ptr {t})"));
                self.set_dst(*dst, &v);
            }
            Stmt::Panic(e) => {
                let v = self.expr(e);
                self.emit(&format!("call void @\"runtime.gopanic\"(ptr nest null, {{ptr, ptr}} {v}) cold noreturn"));
                self.term("unreachable");
            }
            Stmt::Print { args, newline } => {
                let vals: Vec<_> = args.iter().map(|a| self.expr(a)).collect();
                self.emit("call void @rt_print_lock()");
                for (i, (a, v)) in args.iter().zip(vals).enumerate() {
                    if i > 0 && *newline {
                        self.print_text(b" ");
                    }
                    self.print(&v, a.ty);
                }
                if *newline {
                    self.print_text(b"\n");
                }
                self.emit("call void @rt_print_unlock()");
            }
            Stmt::Send(c, v) => {
                let x = self.expr(v);
                let p = self.spill(v.ty, &x);
                let c = self.expr(c);
                self.emit(&format!("call void @\"runtime.chansend1\"(ptr nest null, ptr {}, ptr {p})", null(&c)));
            }
            Stmt::Recv { dst, ok, chan } => {
                let c = self.expr(chan);
                let p = dst.map_or("null".into(), |d| self.dst_addr(d));
                if ok.is_some() {
                    let r = self.val(&format!("call i8 @\"runtime.chanrecv2\"(ptr nest null, ptr {}, ptr {p})", null(&c)));
                    self.set_dst(*ok, &r);
                } else {
                    self.emit(&format!("call void @\"runtime.chanrecv1\"(ptr nest null, ptr {}, ptr {p})", null(&c)));
                }
            }
            Stmt::Select { cases, default, chosen, ok } => self.select(cases, *default, *chosen, *ok),
            Stmt::Close(c) => {
                let c = self.expr(c);
                self.emit(&format!("call void @\"runtime.closechan\"(ptr nest null, ptr {})", null(&c)));
            }
            Stmt::TypeAssert { dst, ok, x } => self.type_assert(*dst, *ok, x),
            Stmt::MakeSlice { dst, len, cap } => {
                let t = self.p.vars[*dst as usize].ty;
                let rt = self.rtype(self.p.types.elem(t));
                let (n, c) = (self.int(len), self.int(cap));
                let out = self.alloca(t);
                self.emit(&format!("call void @rt_makeslice(ptr {out}, ptr {rt}, i64 {n}, i64 {c})"));
                let v = self.take_slice(t, &out);
                self.set_dst(Some(*dst), &v);
            }
            Stmt::MakeMap { dst, hint } => {
                let rt = self.rtype(self.p.vars[*dst as usize].ty);
                let n = hint.as_ref().map_or("0".into(), |n| self.int(n));
                let v = self.val(&format!("call ptr @\"runtime.makemap\"(ptr nest null, ptr {rt}, i64 {n}, ptr null)"));
                self.set_dst(Some(*dst), &v);
            }
            Stmt::MakeChan { dst, size } => {
                let rt = self.rtype(self.p.vars[*dst as usize].ty);
                let n = size.as_ref().map_or("0".into(), |n| self.int(n));
                let v = self.val(&format!("call ptr @\"runtime.makechan\"(ptr nest null, ptr {rt}, i64 {n})"));
                self.set_dst(Some(*dst), &v);
            }
            Stmt::MapGet { dst, ok, map, key } => {
                let (rt, m, kp) = self.map_key(map, key);
                let r = self.val(&format!("call {{ptr, i8}} @\"runtime.mapaccess2\"(ptr nest null, ptr {rt}, ptr {m}, ptr {kp})"));
                let p = self.extract("{ptr, i8}", &r, 0);
                let found = self.extract("{ptr, i8}", &r, 1);
                let found = self.val(&format!("icmp ne i8 {found}, 0"));
                if dst.is_some() {
                    let t = self.p.types.elem(map.ty);
                    let zero = self.zero(t);
                    self.set_dst(*dst, &zero);
                    let (a, b) = (self.new_label("found"), self.new_label("done"));
                    self.cond_br(&found, &a, &b);
                    self.label(&a);
                    let v = self.load(t, &p);
                    self.set_dst(*dst, &v);
                    self.label(&b);
                }
                if ok.is_some() {
                    let v = self.from_i1(&found);
                    self.set_dst(*ok, &v);
                }
            }
            Stmt::MapSet { map, key, value } => {
                let v = self.expr(value);
                let (rt, m, kp) = self.map_key(map, key);
                let p = self.val(&format!("call ptr @\"runtime.mapassign\"(ptr nest null, ptr {rt}, ptr {m}, ptr {kp})"));
                self.store(value.ty, &v, &p);
            }
            Stmt::MapDelete { map, key } => {
                let (rt, m, kp) = self.map_key(map, key);
                self.emit(&format!("call void @\"runtime.mapdelete\"(ptr nest null, ptr {rt}, ptr {m}, ptr {kp})"));
            }
            Stmt::Clear(x) => {
                let v = self.expr(x);
                if let Kind::Slice(e) = *self.p.types.ukind(x.ty) {
                    let (p, n) = self.parts(x.ty, &v);
                    let size = self.p.types.size_align(e).0;
                    let bytes = self.val(&format!("mul i64 {n}, {size}"));
                    self.emit(&format!("call void @llvm.memset.p0.i64(ptr {p}, i8 0, i64 {bytes}, i1 false)"));
                } else {
                    let rt = self.rtype(x.ty);
                    self.emit(&format!("call void @\"runtime.mapclear\"(ptr nest null, ptr {rt}, ptr {})", null(&v)));
                }
            }
            Stmt::Append { dst, slice, elems, spread } => self.append(*dst, slice, elems, spread.as_ref()),
            Stmt::KeepAlive(v) => {
                for x in v {
                    let v = self.expr(x);
                    self.emit(&format!("call void asm sideeffect \"\", \"X,~{{memory}}\"(ptr {v})"));
                }
            }
            Stmt::Copy { dst, to, from } => {
                let size = self.p.types.size_align(self.p.types.elem(to.ty)).0;
                let (d, s) = (self.expr(to), self.expr(from));
                let ((dp, dn), (sp, sn)) = (self.parts(to.ty, &d), self.parts(from.ty, &s));
                let n = self.val(&format!("call i64 @rt_copy(ptr {dp}, i64 {dn}, ptr {sp}, i64 {sn}, i64 {size})"));
                self.set_dst(*dst, &n);
            }
            Stmt::MapIterInit { it, map } => {
                let m = self.expr(map);
                let p = self.var_addr(*it).0;
                let zero = self.zero(types::MAP_ITER);
                self.store(types::MAP_ITER, &zero, &p);
                let rt = self.rtype(map.ty);
                self.emit(&format!("call void @\"runtime.rtMapIterInit\"(ptr nest null, ptr {rt}, ptr {}, ptr {p})", null(&m)));
            }
            Stmt::MapIterNext { it, more, key, value } => {
                let p = self.var_addr(*it).0;
                self.emit(&format!("call void @\"runtime.mapIterNext\"(ptr nest null, ptr {p})"));
                // A nil key is the end.
                let kp = self.val(&format!("load ptr, ptr {p}"));
                let c = self.val(&format!("icmp ne ptr {kp}, null"));
                let m = self.from_i1(&c);
                self.set_dst(Some(*more), &m);
                let (a, b) = (self.new_label("entry"), self.new_label("done"));
                self.cond_br(&c, &a, &b);
                self.label(&a);
                for (v, off) in [(key, 0), (value, 8)] {
                    let Some(v) = v else { continue };
                    let a = self.offset(&p, off);
                    let q = self.val(&format!("load ptr, ptr {a}"));
                    let x = self.load(self.p.vars[*v as usize].ty, &q);
                    self.set_dst(Some(*v), &x);
                }
                self.label(&b);
            }
            Stmt::DecodeRune { s, pos, rune, width } => {
                let v = self.expr(s);
                let (p, n) = self.parts(s.ty, &v);
                let i = self.expr(pos);
                let r = self.val(&format!("call i64 @rt_decode_rune(ptr {p}, i64 {n}, i64 {i})"));
                let w = self.val(&format!("lshr i64 {r}, 32"));
                let r = self.val(&format!("trunc i64 {r} to i32"));
                self.set_dst(Some(*rune), &r);
                self.set_dst(Some(*width), &w);
            }
            Stmt::PanicRangeState(e) => {
                let v = self.expr(e);
                self.emit(&format!("call void @rt_panic_range_state(ptr nest null, i64 {v})"));
                self.term("unreachable");
            }
        }
    }

    /// An integer expression extended to 64 bits. Values that do not fit int
    /// become negative, which the runtime rejects.
    fn int(&mut self, e: &Expr) -> String {
        let v = self.expr(e);
        self.extend(&v, e.ty)
    }

    fn type_assert(&mut self, dst: Option<VarId>, ok: Option<VarId>, x: &Expr) {
        let t = dst.map(|d| self.p.vars[d as usize].ty).expect("type assertion has a destination");
        let v = self.expr(x);
        let w = self.type_word(x.ty, &v);
        let (_, d) = self.parts(x.ty, &v);
        let (hit, word) = self.type_matches(&w, t);
        let (good, done) = (self.new_label("good"), self.new_label("done"));
        if let Some(ok) = ok {
            let zero = self.zero(t);
            self.set_dst(dst, &zero);
            let o = self.from_i1(&hit);
            self.set_dst(Some(ok), &o);
            self.cond_br(&hit, &good, &done);
        } else {
            let bad = self.new_label("bad");
            self.cond_br(&hit, &good, &bad);
            self.label(&bad);
            let (st, wt) = (self.rtype(x.ty), self.rtype(t));
            self.emit(&format!("call void @rt_panic_assert(ptr nest null, ptr {st}, ptr {w}, ptr {wt})"));
            self.term("unreachable");
        }
        self.label(&good);
        let u = self.unpack(&d, &word, t);
        self.set_dst(dst, &u);
        self.label(&done);
    }

    fn append(&mut self, dst: VarId, slice: &Expr, elems: &[Expr], spread: Option<&Expr>) {
        let t = slice.ty;
        let s = self.expr(slice);
        let el = self.p.types.elem(t);
        let size = self.p.types.size_align(el).0;
        let late = self.f.dead.is_some(); // see liveness.rs: nothing may be left in spill slots
        let mut vals: Vec<_> = if late { vec![] } else { elems.iter().map(|a| self.expr(a)).collect() };
        let (mut src, mut extra) = (None, elems.len().to_string());
        if let Some(x) = spread {
            let v = self.expr(x);
            let (p, n) = self.parts(x.ty, &v);
            (src, extra) = (Some(p), n);
        }
        // Local to this function, so that LLVM keeps them in registers.
        let (ptr_slot, cap_slot) = (self.alloca_ll("ptr", 8), self.alloca_ll("i64", 8));
        let (base, len, cap) = (self.extract(SLICE, &s, 0), self.extract(SLICE, &s, 1), self.extract(SLICE, &s, 2));
        self.emit(&format!("store ptr {base}, ptr {ptr_slot}"));
        self.emit(&format!("store i64 {cap}, ptr {cap_slot}"));
        let need = self.val(&format!("add i64 {len}, {extra}"));
        let c = self.val(&format!("icmp ugt i64 {need}, {cap}"));
        let (grow, ok) = (self.new_label("grow"), self.new_label("ok"));
        self.cond_br(&c, &grow, &ok);
        self.label(&grow);
        let rt = self.rtype(el);
        let new = self.val(&format!("call {{ptr, i64}} @rt_growslice(ptr {base}, i64 {len}, i64 {cap}, ptr {rt}, i64 {extra})"));
        let (p, c) = (self.extract("{ptr, i64}", &new, 0), self.extract("{ptr, i64}", &new, 1));
        self.emit(&format!("store ptr {p}, ptr {ptr_slot}"));
        self.emit(&format!("store i64 {c}, ptr {cap_slot}"));
        self.label(&ok);
        let p = self.val(&format!("load ptr, ptr {ptr_slot}"));
        let off = self.val(&format!("mul i64 {len}, {size}"));
        let to = self.val(&format!("getelementptr i8, ptr {p}, i64 {off}"));
        if let Some(src) = src {
            let n = self.val(&format!("mul i64 {extra}, {size}"));
            self.emit(&format!("call void @llvm.memmove.p0.p0.i64(ptr {to}, ptr {src}, i64 {n}, i1 false)"));
        }
        if late {
            vals = elems.iter().map(|a| self.expr(a)).collect();
        }
        for (i, v) in vals.iter().enumerate() {
            let a = self.offset(&to, i as u64 * size);
            self.store(el, v, &a);
        }
        let cap = self.val(&format!("load i64, ptr {cap_slot}"));
        let v = self.aggregate(SLICE, &[("ptr", &p), ("i64", &need), ("i64", &cap)]);
        self.set_dst(Some(dst), &v);
    }

    /// Oracle: walkSelectCases in cmd/compile/internal/walk/select.go.
    fn select(&mut self, cases: &[SelectCase], default: bool, chosen: VarId, ok: VarId) {
        let n = cases.len();
        let mut list = vec![];
        for c in cases {
            let ch = self.expr(&c.chan);
            let elem = match (&c.send, c.dst) {
                (Some(v), _) => {
                    let x = self.expr(v);
                    self.spill(v.ty, &x)
                }
                (None, Some(d)) => self.dst_addr(d),
                _ => "null".into(),
            };
            list.push((null(&ch).to_string(), elem));
        }
        let (index, received) = match (&list[..], default) {
            ([], false) => {
                self.emit("call void @\"runtime.block\"(ptr nest null)");
                ("-1".into(), None)
            }
            ([], true) => ("-1".into(), None),
            ([(c, v)], false) if cases[0].send.is_some() => {
                self.emit(&format!("call void @\"runtime.chansend1\"(ptr nest null, ptr {c}, ptr {v})"));
                ("0".into(), None)
            }
            ([(c, v)], false) => ("0".into(), Some(self.val(&format!("call i8 @\"runtime.chanrecv2\"(ptr nest null, ptr {c}, ptr {v})")))),
            ([(c, v)], true) => {
                let (done, received) = if cases[0].send.is_some() {
                    (self.val(&format!("call i8 @\"runtime.selectnbsend\"(ptr nest null, ptr {c}, ptr {v})")), None)
                } else {
                    let r = self.val(&format!("call {{i8, i8}} @\"runtime.selectnbrecv\"(ptr nest null, ptr {v}, ptr {c})"));
                    (self.extract("{i8, i8}", &r, 0), Some(self.extract("{i8, i8}", &r, 1)))
                };
                let done = self.val(&format!("zext i8 {done} to i64"));
                (self.val(&format!("sub i64 {done}, 1")), received)
            }
            _ => {
                // Sends come first.
                let (sends, recvs): (Vec<_>, Vec<_>) = (0..n).partition(|i| cases[*i].send.is_some());
                let order = [&sends[..], &recvs[..]].concat();
                let array = self.alloca_ll(&format!("[{n} x {{ptr, ptr}}]"), 8);
                let scratch = self.alloca_ll(&format!("[{} x i16]", 2 * n), 2);
                for (at, i) in order.iter().enumerate() {
                    for (o, v) in [(0, &list[*i].0), (8, &list[*i].1)] {
                        let a = self.offset(&array, 16 * at as u64 + o);
                        self.emit(&format!("store ptr {v}, ptr {a}"));
                    }
                }
                let r = self.val(&format!(
                    "call {{i64, i8}} @\"runtime.selectgo\"(ptr nest null, ptr {array}, ptr {scratch}, ptr null, i64 {}, i64 {}, i8 {})",
                    sends.len(), recvs.len(), !default as u8
                ));
                let mut index = self.extract("{i64, i8}", &r, 0);
                if order.iter().enumerate().any(|(at, i)| at != *i) {
                    // Back to the order of the source.
                    let at = index.clone();
                    index = "-1".into();
                    for (j, i) in order.iter().enumerate() {
                        let c = self.val(&format!("icmp eq i64 {at}, {j}"));
                        index = self.val(&format!("select i1 {c}, i64 {i}, i64 {index}"));
                    }
                }
                (index, Some(self.extract("{i64, i8}", &r, 1)))
            }
        };
        self.set_dst(Some(ok), &received.unwrap_or("0".into()));
        self.set_dst(Some(chosen), &index);
    }

    fn print_text(&mut self, s: &[u8]) {
        let p = self.bytes(s);
        self.emit(&format!("call void @rt_print_string(ptr {p}, i64 {})", s.len()));
    }
    fn print(&mut self, v: &str, t: Ty) {
        let types = &self.p.types;
        match types.ukind(t) {
            Kind::Basic(Basic::Bool) => self.emit(&format!("call void @rt_print_bool(i8 zeroext {v})")),
            Kind::Basic(Basic::String) => {
                let (p, n) = self.parts(t, v);
                self.emit(&format!("call void @rt_print_string(ptr {p}, i64 {n})"));
            }
            Kind::Basic(Basic::Float32) => self.emit(&format!("call void @rt_print_float32(float {v})")),
            Kind::Basic(Basic::Float64) => self.emit(&format!("call void @rt_print_float(double {v})")),
            Kind::Basic(b @ (Basic::Complex64 | Basic::Complex128)) => {
                let (f, part) = if *b == Basic::Complex64 { ("rt_print_complex64", "float") } else { ("rt_print_complex", "double") };
                let (r, i) = self.parts(t, v);
                self.emit(&format!("call void @{f}({part} {r}, {part} {i})"));
            }
            Kind::Basic(b) if b.int_info().is_some() => {
                let hex = types.as_named(t).is_some_and(|n| n.pkg == "runtime" && n.name == "runtime.hex");
                let f = if hex { "hex" } else if types.is_unsigned(t) { "uint" } else { "int" };
                let v = self.extend(v, t);
                self.emit(&format!("call void @rt_print_{f}(i64 {v})"));
            }
            Kind::Slice(_) => {
                let (p, n) = self.parts(t, v);
                let c = self.extract(SLICE, v, 2);
                self.emit(&format!("call void @rt_print_slice(ptr {p}, i64 {n}, i64 {c})"));
            }
            Kind::Interface(_) => {
                let (a, b) = self.parts(t, v);
                self.emit(&format!("call void @rt_print_iface(ptr {a}, ptr {b})"));
            }
            _ => self.emit(&format!("call void @rt_print_ptr(ptr {})", null(v))),
        }
    }
}
