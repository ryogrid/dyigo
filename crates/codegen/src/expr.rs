//! Expressions.

use crate::{global_name, Gen, VarLoc};
use dyigo_syntax::{ast::*, parser::unparen};
use dyigo_types::constant::rat_to_f32;
use dyigo_types::*;

impl Gen {
    pub(crate) fn expr_tv(&mut self, e: &Expr) -> (String, Ty) {
        let v = self.expr(e);
        (v, self.info.types.default_type(self.info.tv[&e.id].ty))
    }
    /// Evaluates `e` and converts it implicitly to `t`.
    pub(crate) fn expr_as(&mut self, e: &Expr, t: Ty) -> String {
        let (v, from) = self.expr_tv(e);
        self.convert(&v, from, t)
    }
    /// A condition as i1.
    pub(crate) fn cond(&mut self, e: &Expr) -> String {
        let v = self.expr(e);
        self.val(&format!("icmp ne i8 {v}, 0"))
    }
    fn from_i1(&mut self, v: &str) -> String {
        self.val(&format!("zext i1 {v} to i8"))
    }

    fn constant(&mut self, c: &Const, t: Ty) -> String {
        let types = &self.info.types;
        match c {
            Const::Bool(b) => (*b as u8).to_string(),
            Const::Str(s) => {
                let p = self.bytes(s);
                format!("{{ptr {p}, i64 {}}}", s.len())
            }
            _ if types.is_float(t) => {
                let v = match types.basic(t) {
                    Some(Basic::Float32) => rat_to_f32(&c.to_rat().unwrap()) as f64,
                    _ => c.to_f64(),
                };
                format!("0x{:016X}", v.to_bits())
            }
            _ => c.to_int().unwrap_or_default().to_string(),
        }
    }

    /// Evaluates to a single value of the expression's recorded type.
    pub(crate) fn expr(&mut self, e: &Expr) -> String {
        let tv = self.info.tv[&e.id].clone();
        if let Some(c) = &tv.val {
            return self.constant(c, tv.ty);
        }
        if tv.mode == Mode::Nil {
            return "zeroinitializer".into();
        }
        match &e.kind {
            ExprKind::Paren(x) => self.expr(x),
            ExprKind::Ident(_) => {
                let o = self.info.uses[&e.id];
                match self.info.objs[o as usize].kind.clone() {
                    ObjKind::Var { global: true, .. } => {
                        let n = global_name(&self.info.objs[o as usize]);
                        self.load(tv.ty, &n)
                    }
                    ObjKind::Var { .. } => {
                        let l = self.var_loc(o);
                        self.load_loc(&l, tv.ty)
                    }
                    ObjKind::Func(i) => {
                        let s = format!("@{:?}", self.info.funcs[i as usize].symbol);
                        self.closure(&s, &[])
                    }
                    _ => unreachable!(),
                }
            }
            ExprKind::FuncLit { sig, body } => self.func_lit(e, sig, body),
            ExprKind::CompositeLit { elems, .. } => {
                if let Kind::Pointer(b) = *self.info.types.ukind(tv.ty) {
                    return self.new_composite(b, elems); // elided &T{...}
                }
                self.composite(tv.ty, elems)
            }
            ExprKind::Selector(x, _) => {
                let sel = self.info.selections[&e.id].clone();
                match &sel.kind {
                    SelKind::Field => {
                        let (v, t, addr) = self.operand(x);
                        let (v, t, addr) = self.walk(&v, t, addr, &sel.path);
                        if v.is_empty() { self.load(t, &addr.unwrap()) } else { v }
                    }
                    SelKind::MethodExpr { name } => self.method_expr(e, name),
                    _ => self.method_value(e, x, &sel),
                }
            }
            ExprKind::Index(x, i) => {
                let (xt, et) = (self.info.types.default_type(self.info.tv[&x.id].ty), tv.ty);
                match *self.info.types.ukind(xt) {
                    Kind::Map(..) => self.map_get(x, &i[0], false).0,
                    Kind::Basic(_) => {
                        let v = self.expr(x);
                        let (p, n) = self.parts(xt, &v);
                        let i = self.index_value(&i[0], &n);
                        let a = self.val(&format!("getelementptr i8, ptr {p}, i64 {i}"));
                        self.load(et, &a)
                    }
                    Kind::Array(n, _) if tv.mode != Mode::Var => {
                        let v = self.expr(x);
                        let p = self.spill(xt, &v);
                        let i = self.index_value(&i[0], &n.to_string());
                        let a = self.element(&p, et, &i);
                        self.load(et, &a)
                    }
                    _ => {
                        let a = self.addr(e);
                        self.load(et, &a)
                    }
                }
            }
            ExprKind::Slice(x, parts) => self.slice(e, x, parts),
            ExprKind::TypeAssert(x, _) => self.type_assert(x, tv.ty, false).0,
            ExprKind::Call { .. } => {
                let mut r = self.call(e);
                if r.len() == 1 { r.pop().unwrap() } else { String::new() }
            }
            ExprKind::Star(x) => {
                let p = self.expr(x);
                self.nil_check(&p);
                self.load(tv.ty, &p)
            }
            ExprKind::Unary(op, x) => self.unary(*op, x, tv.ty),
            ExprKind::Binary(op, x, y) => self.binary(*op, x, y, tv.ty),
            _ => unreachable!("expression kind"),
        }
    }

    /// Evaluates an expression yielding several values. With `want` == 2,
    /// comma-ok forms yield their second value.
    pub(crate) fn multi(&mut self, e: &Expr, want: usize) -> Vec<(String, Ty)> {
        let t = self.info.tv[&e.id].ty;
        if let Kind::Tuple(tys) = self.info.types.kind(t).clone() {
            return self.call(unparen(e)).into_iter().zip(tys).collect();
        }
        if want != 2 {
            return vec![self.expr_tv(e)];
        }
        let (v, ok) = match &unparen(e).kind {
            ExprKind::Index(x, i) => self.map_get(x, &i[0], true),
            ExprKind::TypeAssert(x, _) => self.type_assert(x, t, true),
            ExprKind::Unary(UnOp::Recv, x) => self.recv(x, t),
            _ => unreachable!(),
        };
        vec![(v, t), (ok, Basic::Bool.ty())]
    }

    // ---- addresses

    pub(crate) fn simple_var(&mut self, e: &Expr) -> Option<VarLoc> {
        let e = unparen(e);
        if let ExprKind::Ident(_) = &e.kind {
            let o = *self.info.uses.get(&e.id)?;
            if let ObjKind::Var { global: false, .. } = self.info.objs[o as usize].kind {
                return Some(self.var_loc(o));
            }
        }
        None
    }

    /// The address of an addressable expression. Other operands are copied to a
    /// temporary.
    pub(crate) fn addr(&mut self, e: &Expr) -> String {
        let t = self.info.tv[&e.id].ty;
        match &e.kind {
            ExprKind::Paren(x) => self.addr(x),
            ExprKind::Ident(_) => match self.simple_var(e) {
                Some(VarLoc::Boxed(s)) => self.val(&format!("load ptr, ptr {s}")),
                Some(VarLoc::Stack { ptr, .. }) => ptr,
                // Like gc, all zero-size objects share one address.
                None if self.info.types.size_align(t).0 == 0 => "@rt_zerobase".into(),
                None => global_name(&self.info.objs[self.info.uses[&e.id] as usize]),
            },
            ExprKind::Star(x) => {
                let p = self.expr(x);
                self.nil_check(&p);
                p
            }
            ExprKind::Selector(x, _) => {
                let sel = self.info.selections[&e.id].clone();
                let xt = self.info.tv[&x.id].ty;
                let (v, addr) = if self.info.types.elem_of_ptr(xt).is_some() {
                    (self.expr(x), None)
                } else {
                    (String::new(), Some(self.addr(x)))
                };
                let (v, t, addr) = self.walk(&v, xt, addr, &sel.path);
                match addr {
                    Some(a) => a,
                    None => self.spill(t, &v),
                }
            }
            ExprKind::Index(x, i) => {
                let xt = self.info.tv[&x.id].ty;
                match *self.info.types.ukind(xt) {
                    Kind::Slice(_) => {
                        let s = self.expr(x);
                        let (i, signed) = self.index_expr(&i[0]);
                        let (p, n) = self.parts(xt, &s);
                        self.bounds(&i, &n, signed);
                        self.element(&p, t, &i)
                    }
                    Kind::Array(n, _) => {
                        let p = self.addr(x);
                        let i = self.index_value(&i[0], &n.to_string());
                        self.element(&p, t, &i)
                    }
                    Kind::Pointer(a) => {
                        let Kind::Array(n, _) = *self.info.types.ukind(a) else { unreachable!() };
                        let p = self.expr(x);
                        let i = self.index_value(&i[0], &n.to_string());
                        self.nil_check(&p);
                        self.element(&p, t, &i)
                    }
                    _ => {
                        let v = self.expr(e);
                        self.spill(t, &v)
                    }
                }
            }
            _ => {
                let v = self.expr(e);
                self.spill(t, &v)
            }
        }
    }
    pub(crate) fn element(&mut self, p: &str, t: Ty, i: &str) -> String {
        let ll = self.llty(t);
        self.val(&format!("getelementptr {ll}, ptr {p}, i64 {i}"))
    }
    /// An index as i64, and whether its type is signed.
    fn index_expr(&mut self, e: &Expr) -> (String, bool) {
        let (v, t) = self.expr_tv(e);
        (self.extend(&v, t), !self.info.types.is_unsigned(t))
    }
    fn index_value(&mut self, e: &Expr, n: &str) -> String {
        let (i, signed) = self.index_expr(e);
        self.bounds(&i, n, signed);
        i
    }
    fn bounds(&mut self, i: &str, n: &str, signed: bool) {
        let c = self.val(&format!("icmp uge i64 {i}, {n}"));
        self.check(&c, &format!("@rt_panic_index(i64 {i}, i64 {n}, i8 zeroext {})", signed as u8));
    }
    /// Extends an integer of type `t` to 64 bits.
    pub(crate) fn extend(&mut self, v: &str, t: Ty) -> String {
        let ll = self.llty(t);
        if ll == "i64" {
            return v.to_string();
        }
        let op = if self.info.types.is_unsigned(t) { "zext" } else { "sext" };
        self.val(&format!("{op} {ll} {v} to i64"))
    }

    // ---- maps, channels, slices

    fn map_get(&mut self, x: &Expr, key: &Expr, comma_ok: bool) -> (String, String) {
        let mt = self.info.tv[&x.id].ty;
        let Kind::Map(k, v) = *self.info.types.ukind(mt) else { unreachable!() };
        let m = self.expr(x);
        let kv = self.expr_as(key, k);
        let (rt, kp) = (self.rtype(mt), self.spill(k, &kv));
        let p = self.val(&format!("call ptr @rt_mapget(ptr {rt}, ptr {m}, ptr {kp})"));
        let found = self.val(&format!("icmp ne ptr {p}, null"));
        let slot = self.alloca(v);
        let zero = self.zero(v);
        self.store(v, &zero, &slot);
        let (a, b) = (self.new_label("found"), self.new_label("done"));
        self.cond_br(&found, &a, &b);
        self.label(&a);
        let val = self.load(v, &p);
        self.store(v, &val, &slot);
        self.label(&b);
        let ok = if comma_ok { self.from_i1(&found) } else { String::new() };
        (self.load(v, &slot), ok)
    }

    fn recv(&mut self, x: &Expr, t: Ty) -> (String, String) {
        let c = self.expr(x);
        let slot = self.alloca(t);
        let ok = self.val(&format!("call i8 @rt_recv(ptr {c}, ptr {slot})"));
        (self.load(t, &slot), ok)
    }

    fn slice(&mut self, e: &Expr, x: &Expr, parts: &[Option<Box<Expr>>; 3]) -> String {
        let t = self.info.tv[&e.id].ty;
        let xt = self.info.types.default_type(self.info.tv[&x.id].ty);
        let is_string = self.info.types.is_string(t);
        // Base pointer, length and capacity of the operand; `fixed` if the two agree.
        let (p, len, cap, fixed) = match *self.info.types.ukind(xt) {
            Kind::Array(n, _) => (self.addr(x), n.to_string(), n.to_string(), true),
            Kind::Pointer(a) => {
                let Kind::Array(n, _) = *self.info.types.ukind(a) else { unreachable!() };
                let p = self.expr(x);
                self.nil_check(&p);
                (p, n.to_string(), n.to_string(), true)
            }
            Kind::Slice(_) => {
                let v = self.expr(x);
                let (p, n) = self.parts(xt, &v);
                let c = self.extract("{ptr, i64, i64}", &v, 2);
                (p, n, c, false)
            }
            _ => {
                let v = self.expr(x);
                let (p, n) = self.parts(xt, &v);
                (p, n.clone(), n, true)
            }
        };
        let idx: Vec<_> = parts.iter().map(|p| p.as_ref().map(|p| self.index_expr(p).0)).collect();
        let check = |g: &mut Gen, i: &str, n: &str, kind: u8| {
            let c = g.val(&format!("icmp ugt i64 {i}, {n}"));
            g.check(&c, &format!("@rt_panic_slice(i64 {i}, i64 {n}, i32 {kind})"));
        };
        let mut max = cap.clone();
        if let Some(k) = &idx[2] {
            check(self, k, &cap, 3);
            max = k.clone();
        }
        let hi = match &idx[1] {
            Some(j) => {
                check(self, j, &max, if idx[2].is_some() { 4 } else { fixed as u8 });
                j.clone()
            }
            None => len,
        };
        let lo = idx[0].clone().unwrap_or("0".into());
        if idx[0].is_some() {
            check(self, &lo, &hi, 2);
        }
        let size = if is_string { 1 } else { self.info.types.size_align(self.elem(t)).0 };
        let newlen = self.val(&format!("sub i64 {hi}, {lo}"));
        let newcap = self.val(&format!("sub i64 {max}, {lo}"));
        // An empty result keeps the base, so it never points past the object.
        let off = self.val(&format!("mul i64 {lo}, {size}"));
        let z = self.val(&format!("icmp eq i64 {}, 0", if is_string { &newlen } else { &newcap }));
        let off = self.val(&format!("select i1 {z}, i64 0, i64 {off}"));
        let q = self.val(&format!("getelementptr i8, ptr {p}, i64 {off}"));
        if is_string {
            return self.aggregate("{ptr, i64}", &[("ptr", &q), ("i64", &newlen)]);
        }
        self.aggregate("{ptr, i64, i64}", &[("ptr", &q), ("i64", &newlen), ("i64", &newcap)])
    }

    // ---- composite literals

    fn composite(&mut self, t: Ty, elems: &[Element]) -> String {
        match *self.info.types.ukind(t) {
            Kind::Slice(el) => {
                let n = self.count(elems);
                let at = self.info.types.mk(Kind::Array(n, el));
                let p = self.new_object(at);
                self.fill(&p, at, elems);
                let n = n.to_string();
                self.aggregate("{ptr, i64, i64}", &[("ptr", &p), ("i64", &n), ("i64", &n)])
            }
            Kind::Map(k, v) => {
                let rt = self.rtype(t);
                let m = self.val(&format!("call ptr @rt_makemap(ptr {rt}, i64 {})", elems.len()));
                for e in elems {
                    let kv = self.expr_as(e.key.as_ref().unwrap(), k);
                    let vv = self.expr_as(&e.value, v);
                    let kp = self.spill(k, &kv);
                    let p = self.val(&format!("call ptr @rt_mapassign(ptr {rt}, ptr {m}, ptr {kp})"));
                    self.store(v, &vv, &p);
                }
                m
            }
            _ => {
                let p = self.alloca(t);
                let zero = self.zero(t);
                self.store(t, &zero, &p);
                self.fill(&p, t, elems);
                self.load(t, &p)
            }
        }
    }
    /// `&T{...}`
    fn new_composite(&mut self, t: Ty, elems: &[Element]) -> String {
        let p = self.new_object(t);
        self.fill(&p, t, elems);
        p
    }
    fn key_value(&self, k: &Expr) -> i64 {
        self.info.tv[&k.id].val.as_ref().unwrap().to_i64().unwrap()
    }
    fn count(&self, elems: &[Element]) -> i64 {
        let (mut i, mut max) = (0, 0);
        for e in elems {
            if let Some(k) = &e.key {
                i = self.key_value(k);
            }
            i += 1;
            max = max.max(i);
        }
        max
    }
    /// Stores the elements of a literal into zeroed memory.
    fn fill(&mut self, p: &str, t: Ty, elems: &[Element]) {
        match self.info.types.ukind(t).clone() {
            Kind::Struct(fields) => {
                let offs = self.info.types.struct_layout(t).0;
                for (i, e) in elems.iter().enumerate() {
                    let i = match &e.key {
                        Some(Expr { kind: ExprKind::Ident(n), .. }) => fields.iter().position(|f| f.name == *n).unwrap(),
                        _ => i,
                    };
                    let a = self.offset(p, offs[i]);
                    self.fill_one(&a, fields[i].ty, &e.value);
                }
            }
            Kind::Array(_, el) => {
                let size = self.info.types.size_align(el).0;
                let mut i = 0;
                for e in elems {
                    if let Some(k) = &e.key {
                        i = self.key_value(k) as u64;
                    }
                    let a = self.offset(p, i * size);
                    self.fill_one(&a, el, &e.value);
                    i += 1;
                }
            }
            _ => {
                let v = self.composite(t, elems);
                self.store(t, &v, p);
            }
        }
    }
    fn fill_one(&mut self, p: &str, t: Ty, e: &Expr) {
        if let ExprKind::CompositeLit { elems, .. } = &e.kind {
            let same = self.info.tv[&e.id].ty == t;
            if same && matches!(self.info.types.ukind(t), Kind::Struct(_) | Kind::Array(..)) {
                return self.fill(p, t, elems);
            }
        }
        let v = self.expr_as(e, t);
        self.store(t, &v, p);
    }

    // ---- interfaces

    /// The dynamic type word of an interface value.
    pub(crate) fn type_word(&mut self, t: Ty, v: &str) -> String {
        let (w, _) = self.parts(t, v);
        if matches!(self.info.types.ukind(t), Kind::Interface(m) if m.is_empty()) {
            return w;
        }
        let (a, b) = (self.new_label("itab"), self.new_label("type"));
        let c = self.val(&format!("icmp eq ptr {w}, null"));
        let from = self.f.block.clone();
        self.cond_br(&c, &b, &a);
        self.label(&a);
        let t = self.val(&format!("load ptr, ptr {w}"));
        self.label(&b);
        self.val(&format!("phi ptr [null, %{from}], [{t}, %{a}]"))
    }

    /// Implicit conversion; only conversions to interfaces change the representation.
    pub(crate) fn convert(&mut self, v: &str, from: Ty, to: Ty) -> String {
        if from == to || !self.info.types.is_interface(to) || from == Basic::UntypedNil.ty() {
            return v.to_string();
        }
        let empty = matches!(self.info.types.ukind(to), Kind::Interface(m) if m.is_empty());
        if self.info.types.is_interface(from) {
            if self.info.types.under(from) == self.info.types.under(to) {
                return v.to_string();
            }
            let mut w = self.type_word(from, v);
            let (_, d) = self.parts(from, v);
            if !empty {
                let rt = self.rtype(to);
                w = self.val(&format!("call ptr @rt_itab(ptr {rt}, ptr {w})"));
            }
            return self.aggregate("{ptr, ptr}", &[("ptr", &w), ("ptr", &d)]);
        }
        let from = self.info.types.default_type(from);
        let w = if empty { self.rtype(from) } else { self.itab(to, from) };
        let d = if self.is_direct(from) {
            v.replace("zeroinitializer", "null")
        } else {
            let p = self.new_object(from);
            self.store(from, v, &p);
            p
        };
        self.aggregate("{ptr, ptr}", &[("ptr", &w), ("ptr", &d)])
    }

    /// Tests whether a dynamic type word matches `t`, and the type word an
    /// interface value of type `t` would have.
    pub(crate) fn type_matches(&mut self, word: &str, t: Ty) -> (String, String) {
        let rt = self.rtype(t);
        match self.info.types.ukind(t) {
            Kind::Interface(m) if m.is_empty() => (self.val(&format!("icmp ne ptr {word}, null")), word.to_string()),
            Kind::Interface(_) => {
                let i = self.val(&format!("call ptr @rt_itab(ptr {rt}, ptr {word})"));
                (self.val(&format!("icmp ne ptr {i}, null")), i)
            }
            _ => (self.val(&format!("icmp eq ptr {word}, {rt}")), word.to_string()),
        }
    }
    /// The value of type `t` in an interface known to hold it.
    pub(crate) fn unpack(&mut self, data: &str, word: &str, t: Ty) -> String {
        if self.info.types.is_interface(t) {
            return self.aggregate("{ptr, ptr}", &[("ptr", word), ("ptr", data)]);
        }
        if self.is_direct(t) { data.to_string() } else { self.load(t, data) }
    }

    fn type_assert(&mut self, x: &Expr, t: Ty, comma_ok: bool) -> (String, String) {
        let xt = self.info.tv[&x.id].ty;
        let v = self.expr(x);
        let w = self.type_word(xt, &v);
        let (_, d) = self.parts(xt, &v);
        let (ok, word) = self.type_matches(&w, t);
        if !comma_ok {
            let (good, bad) = (self.new_label("good"), self.new_label("bad"));
            self.cond_br(&ok, &good, &bad);
            self.label(&bad);
            let (st, wt) = (self.rtype(xt), self.rtype(t));
            self.emit(&format!("call void @rt_panic_assert(ptr {st}, ptr {w}, ptr {wt})"));
            self.term("unreachable");
            self.label(&good);
            return (self.unpack(&d, &word, t), String::new());
        }
        let slot = self.alloca(t);
        let zero = self.zero(t);
        self.store(t, &zero, &slot);
        let (good, done) = (self.new_label("good"), self.new_label("done"));
        self.cond_br(&ok, &good, &done);
        self.label(&good);
        let u = self.unpack(&d, &word, t);
        self.store(t, &u, &slot);
        self.label(&done);
        let ok = self.from_i1(&ok);
        (self.load(t, &slot), ok)
    }

    // ---- operators

    fn unary(&mut self, op: UnOp, x: &Expr, t: Ty) -> String {
        let ll = self.llty(t);
        match op {
            UnOp::Addr => {
                if let ExprKind::CompositeLit { elems, .. } = &unparen(x).kind {
                    let et = self.elem(t);
                    return self.new_composite(et, elems);
                }
                self.addr(x)
            }
            UnOp::Recv => self.recv(x, t).0,
            UnOp::Plus => self.expr(x),
            UnOp::Not => {
                let v = self.expr(x);
                self.val(&format!("xor i8 {v}, 1"))
            }
            UnOp::Compl => {
                let v = self.expr(x);
                self.val(&format!("xor {ll} {v}, -1"))
            }
            UnOp::Neg => {
                let v = self.expr(x);
                if self.info.types.is_float(t) {
                    self.val(&format!("fneg {ll} {v}"))
                } else {
                    self.val(&format!("sub {ll} 0, {v}"))
                }
            }
            UnOp::Tilde => unreachable!(),
        }
    }

    fn binary(&mut self, op: BinOp, x: &Expr, y: &Expr, t: Ty) -> String {
        if matches!(op, BinOp::LAnd | BinOp::LOr) {
            let a = self.cond(x);
            let from = self.f.block.clone();
            let (rhs, done) = (self.new_label("rhs"), self.new_label("done"));
            let short = (op == BinOp::LOr) as u8;
            if op == BinOp::LAnd {
                self.cond_br(&a, &rhs, &done);
            } else {
                self.cond_br(&a, &done, &rhs);
            }
            self.label(&rhs);
            let b = self.expr(y);
            let b_block = self.f.block.clone();
            self.label(&done);
            return self.val(&format!("phi i8 [{short}, %{from}], [{b}, %{b_block}]"));
        }
        let (a, at) = self.expr_tv(x);
        let (b, bt) = self.expr_tv(y);
        if op.is_comparison() {
            let c = self.compare(op, &a, at, &b, bt);
            return self.from_i1(&c);
        }
        self.arith(op, &a, t, &b, bt)
    }

    /// Arithmetic on operands of type `t`; `bt` is the type of a shift count.
    pub(crate) fn arith(&mut self, op: BinOp, a: &str, t: Ty, b: &str, bt: Ty) -> String {
        let ll = self.llty(t);
        let types = &self.info.types;
        if types.is_string(t) {
            let ((p, n), (q, m)) = (self.parts(t, a), self.parts(t, b));
            return self.val(&format!("call {{ptr, i64}} @rt_concat(ptr {p}, i64 {n}, ptr {q}, i64 {m})"));
        }
        if types.is_float(t) {
            let o = match op {
                BinOp::Add => "fadd",
                BinOp::Sub => "fsub",
                BinOp::Mul => "fmul",
                _ => "fdiv",
            };
            return self.val(&format!("{o} {ll} {a}, {b}"));
        }
        let unsigned = types.is_unsigned(t);
        let o = match op {
            BinOp::Add => "add",
            BinOp::Sub => "sub",
            BinOp::Mul => "mul",
            BinOp::And => "and",
            BinOp::Or => "or",
            BinOp::Xor => "xor",
            BinOp::AndNot => {
                let n = self.val(&format!("xor {ll} {b}, -1"));
                return self.val(&format!("and {ll} {a}, {n}"));
            }
            BinOp::Div | BinOp::Rem => {
                let z = self.val(&format!("icmp eq {ll} {b}, 0"));
                self.check(&z, "@rt_panic_divide()");
                let div = op == BinOp::Div;
                if unsigned {
                    return self.val(&format!("{} {ll} {a}, {b}", if div { "udiv" } else { "urem" }));
                }
                // MinInt / -1 wraps in Go and is undefined in LLVM.
                let m = self.val(&format!("icmp eq {ll} {b}, -1"));
                let d = self.val(&format!("select i1 {m}, {ll} 1, {ll} {b}"));
                let r = self.val(&format!("{} {ll} {a}, {d}", if div { "sdiv" } else { "srem" }));
                let s = if div { self.val(&format!("sub {ll} 0, {a}")) } else { "0".into() };
                return self.val(&format!("select i1 {m}, {ll} {s}, {ll} {r}"));
            }
            BinOp::Shl | BinOp::Shr => {
                let mut n = self.extend(b, bt);
                if !self.info.types.is_unsigned(bt) {
                    let c = self.val(&format!("icmp slt i64 {n}, 0"));
                    self.check(&c, "@rt_panic_shift()");
                }
                let w = self.info.types.size_align(t).0 * 8;
                let fits = self.val(&format!("icmp ult i64 {n}, {w}"));
                let arithmetic = op == BinOp::Shr && !unsigned;
                if arithmetic {
                    n = self.val(&format!("select i1 {fits}, i64 {n}, i64 {}", w - 1));
                }
                if ll != "i64" {
                    n = self.val(&format!("trunc i64 {n} to {ll}"));
                }
                let o = if op == BinOp::Shl { "shl" } else if unsigned { "lshr" } else { "ashr" };
                let r = self.val(&format!("{o} {ll} {a}, {n}"));
                return if arithmetic { r } else { self.val(&format!("select i1 {fits}, {ll} {r}, {ll} 0")) };
            }
            _ => unreachable!(),
        };
        self.val(&format!("{o} {ll} {a}, {b}"))
    }

    /// Compares two values, possibly one interface and one concrete; yields i1.
    pub(crate) fn compare(&mut self, op: BinOp, a: &str, at: Ty, b: &str, bt: Ty) -> String {
        let eq = matches!(op, BinOp::Eq | BinOp::Ne);
        let negate = |g: &mut Gen, v: String| if op == BinOp::Ne { g.val(&format!("xor i1 {v}, true")) } else { v };
        let (ai, bi) = (self.info.types.is_interface(at), self.info.types.is_interface(bt));
        // Comparison with nil: the literal has the other operand's type.
        for (v, o, t) in [(a, b, at), (b, a, bt)] {
            if eq && o == "zeroinitializer" && self.info.types.has_nil(t) {
                let p = if v == "zeroinitializer" {
                    "null".to_string()
                } else if matches!(self.info.types.ukind(t), Kind::Interface(_) | Kind::Slice(_)) {
                    self.parts(t, v).0
                } else {
                    v.to_string()
                };
                let c = self.val(&format!("icmp eq ptr {p}, null"));
                return negate(self, c);
            }
        }
        if ai || bi {
            let a = if ai { a.to_string() } else { self.convert(a, at, ANY) };
            let b = if bi { b.to_string() } else { self.convert(b, bt, ANY) };
            let (at, bt) = (if ai { at } else { ANY }, if bi { bt } else { ANY });
            let (w1, w2) = (self.type_word(at, &a), self.type_word(bt, &b));
            let (d1, d2) = (self.parts(at, &a).1, self.parts(bt, &b).1);
            let r = self.val(&format!("call i8 @rt_iface_eq(ptr {w1}, ptr {d1}, ptr {w2}, ptr {d2})"));
            let c = self.val(&format!("icmp ne i8 {r}, 0"));
            return negate(self, c);
        }
        let ll = self.llty(at);
        let types = &self.info.types;
        if types.is_string(at) {
            let ((p, n), (q, m)) = (self.parts(at, a), self.parts(bt, b));
            if eq {
                let same = self.val(&format!("icmp eq i64 {n}, {m}"));
                let (l, d) = (self.new_label("cmp"), self.new_label("done"));
                let from = self.f.block.clone();
                self.cond_br(&same, &l, &d);
                self.label(&l);
                let r = self.val(&format!("call i8 @rt_streq(ptr {p}, ptr {q}, i64 {n})"));
                let r = self.val(&format!("icmp ne i8 {r}, 0"));
                self.label(&d);
                let c = self.val(&format!("phi i1 [false, %{from}], [{r}, %{l}]"));
                return negate(self, c);
            }
            let r = self.val(&format!("call i32 @rt_strcmp(ptr {p}, i64 {n}, ptr {q}, i64 {m})"));
            return self.val(&format!("icmp {} i32 {r}, 0", predicate(op, false)));
        }
        if types.is_float(at) {
            let p = match op {
                BinOp::Eq => "oeq",
                BinOp::Ne => "une",
                BinOp::Lt => "olt",
                BinOp::Le => "ole",
                BinOp::Gt => "ogt",
                _ => "oge",
            };
            return self.val(&format!("fcmp {p} {ll} {a}, {b}"));
        }
        if matches!(types.ukind(at), Kind::Struct(_) | Kind::Array(..)) {
            let (rt, p, q) = (self.rtype(at), self.spill(at, a), self.spill(at, b));
            let r = self.val(&format!("call i8 @rt_eq(ptr {rt}, ptr {p}, ptr {q})"));
            let c = self.val(&format!("icmp ne i8 {r}, 0"));
            return negate(self, c);
        }
        let unsigned = types.is_unsigned(at);
        self.val(&format!("icmp {} {ll} {a}, {b}", predicate(op, unsigned)))
    }

    // ---- explicit conversions

    pub(crate) fn conv_operand(&mut self, x: &Expr) -> (String, Ty) {
        if self.info.tv[&x.id].mode == Mode::Nil {
            return ("zeroinitializer".into(), Basic::UntypedNil.ty());
        }
        self.expr_tv(x)
    }

    pub(crate) fn conversion(&mut self, v: &str, from: Ty, to: Ty) -> String {
        let types = &self.info.types;
        if from == Basic::UntypedNil.ty() || types.is_interface(to) {
            return self.convert(v, from, to);
        }
        if types.is_numeric(from) && types.is_numeric(to) {
            return self.numeric(v, from, to);
        }
        let name = |g: &Gen, e: Ty| if g.info.types.basic(e) == Some(Basic::Uint8) { "bytes" } else { "runes" };
        match (types.ukind(from).clone(), types.ukind(to).clone()) {
            (Kind::Basic(Basic::String), Kind::Slice(e)) => {
                let (p, n) = self.parts(from, v);
                let (out, f) = (self.alloca(to), name(self, e));
                self.emit(&format!("call void @rt_string_to_{f}(ptr {out}, ptr {p}, i64 {n})"));
                self.load(to, &out)
            }
            (Kind::Slice(e), Kind::Basic(Basic::String)) => {
                let (p, n) = self.parts(from, v);
                let f = name(self, e);
                self.val(&format!("call {{ptr, i64}} @rt_{f}_to_string(ptr {p}, i64 {n})"))
            }
            (Kind::Basic(b), Kind::Basic(Basic::String)) if b != Basic::String => {
                let x = self.extend(v, from);
                self.val(&format!("call {{ptr, i64}} @rt_rune_to_string(i64 {x})"))
            }
            (Kind::Slice(_), k @ (Kind::Array(..) | Kind::Pointer(_))) => {
                let arr = if let Kind::Pointer(a) = k { a } else { to };
                let Kind::Array(n, _) = *self.info.types.ukind(arr) else { unreachable!() };
                let (p, len) = self.parts(from, v);
                let c = self.val(&format!("icmp slt i64 {len}, {n}"));
                self.check(&c, &format!("@rt_panic_to_array(i64 {len}, i64 {n})"));
                if matches!(k, Kind::Pointer(_)) {
                    p
                } else if n == 0 {
                    self.zero(to)
                } else {
                    self.load(to, &p)
                }
            }
            _ => v.to_string(),
        }
    }

    fn numeric(&mut self, v: &str, from: Ty, to: Ty) -> String {
        let (fl, tl) = (self.llty(from), self.llty(to));
        let types = &self.info.types;
        let (fu, tu) = (types.is_unsigned(from), types.is_unsigned(to));
        let (fs, ts) = (types.size_align(from).0, types.size_align(to).0);
        match (types.is_float(from), types.is_float(to)) {
            (true, true) if fs == ts => v.to_string(),
            (true, true) => self.val(&format!("{} {fl} {v} to {tl}", if fs < ts { "fpext" } else { "fptrunc" })),
            (false, true) => self.val(&format!("{} {fl} {v} to {tl}", if fu { "uitofp" } else { "sitofp" })),
            (false, false) if ts == fs => v.to_string(),
            (false, false) if ts < fs => self.val(&format!("trunc {fl} {v} to {tl}")),
            (false, false) => self.val(&format!("{} {fl} {v} to {tl}", if fu { "zext" } else { "sext" })),
            (true, false) => {
                // The same machine conversions as gc on amd64, also out of range.
                let d = if fl == "float" { self.val(&format!("fpext float {v} to double")) } else { v.to_string() };
                let cvt = |g: &mut Gen, d: &str, bits: u64| {
                    let x = g.val(&format!("insertelement <2 x double> zeroinitializer, double {d}, i32 0"));
                    let f = if bits == 64 { "cvttsd2si64" } else { "cvttsd2si" };
                    g.val(&format!("call i{bits} @llvm.x86.sse2.{f}(<2 x double> {x})"))
                };
                if ts == 8 && tu {
                    const TWO63: &str = "0x43E0000000000000";
                    let big = self.val(&format!("fcmp oge double {d}, {TWO63}"));
                    let lo = cvt(self, &d, 64);
                    let s = self.val(&format!("fsub double {d}, {TWO63}"));
                    let hi = cvt(self, &s, 64);
                    let hi = self.val(&format!("or i64 {hi}, -9223372036854775808"));
                    return self.val(&format!("select i1 {big}, i64 {hi}, i64 {lo}"));
                }
                let bits = if ts == 8 || (ts == 4 && tu) { 64 } else { 32 };
                let r = cvt(self, &d, bits);
                if ts * 8 == bits { r } else { self.val(&format!("trunc i{bits} {r} to {tl}")) }
            }
        }
    }
}

fn predicate(op: BinOp, unsigned: bool) -> &'static str {
    match (op, unsigned) {
        (BinOp::Eq, _) => "eq",
        (BinOp::Ne, _) => "ne",
        (BinOp::Lt, false) => "slt",
        (BinOp::Le, false) => "sle",
        (BinOp::Gt, false) => "sgt",
        (_, false) => "sge",
        (BinOp::Lt, true) => "ult",
        (BinOp::Le, true) => "ule",
        (BinOp::Gt, true) => "ugt",
        (_, true) => "uge",
    }
}
