//! Expressions.

use crate::data::hex;
use crate::{global_name, null, Emit};
use dyigo_syntax::hash::HashSet;
use dyigo_tir::*;

fn predicate(op: CmpOp, unsigned: bool) -> &'static str {
    match (op, unsigned) {
        (CmpOp::Eq, _) => "eq",
        (CmpOp::Ne, _) => "ne",
        (CmpOp::Lt, false) => "slt",
        (CmpOp::Le, false) => "sle",
        (CmpOp::Gt, false) => "sgt",
        (CmpOp::Ge, false) => "sge",
        (CmpOp::Lt, true) => "ult",
        (CmpOp::Le, true) => "ule",
        (CmpOp::Gt, true) => "ugt",
        (CmpOp::Ge, true) => "uge",
    }
}

/// A part of a struct for comparisons.
#[derive(Clone, Copy)]
pub(crate) enum Part {
    /// Bytes that are equal exactly if the values are.
    Memory(u64),
    Value(Ty),
}

const SLICE: &str = "{ptr, i64, i64}";

/// Small parts of an aggregate not stored yet, see `Emit::flush`.
#[derive(Default)]
struct Words {
    /// The size of the aggregate.
    end: u64,
    /// The offset of the word, and offset, size and value of each part.
    at: u64,
    parts: Vec<(u64, u64, String)>,
    /// Words stored before.
    done: HashSet<u64>,
}

impl Emit {
    /// A condition as i1.
    pub(crate) fn cond(&mut self, e: &Expr) -> String {
        let outer = self.set_pos(e.pos);
        let v = self.cond_at(e);
        self.set_pos(outer);
        v
    }
    fn cond_at(&mut self, e: &Expr) -> String {
        match &e.kind {
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Unary(UnOp::Not, x) => {
                let v = self.cond(x);
                self.val(&format!("xor i1 {v}, true"))
            }
            ExprKind::Compare(op, a, b) => {
                let t = a.ty;
                if self.p.types.is_interface(t) {
                    for (x, y) in [(a, b), (b, a)] {
                        match &y.kind {
                            ExprKind::ToIface(v) if !self.p.types.is_interface(v.ty) && self.p.types.comparable(v.ty) => {
                                let (i, c);
                                if std::ptr::eq(x, a) {
                                    i = self.expr(x);
                                    c = self.expr(v);
                                } else {
                                    c = self.expr(v);
                                    i = self.expr(x);
                                }
                                return self.compare_mixed(*op, &i, x.ty, &c, v.ty);
                            }
                            _ => {}
                        }
                    }
                }
                let (a, b) = (self.expr(a), self.expr(b));
                self.compare(*op, &a, &b, t)
            }
            ExprKind::IsNil(x) => {
                let v = self.expr(x);
                let p = match self.p.types.ukind(x.ty) {
                    _ if v == "zeroinitializer" => "null".into(),
                    Kind::Interface(_) | Kind::Slice(_) => self.parts(x.ty, &v).0,
                    _ => v,
                };
                self.val(&format!("icmp eq ptr {p}, null"))
            }
            ExprKind::AndAnd(a, b) | ExprKind::OrOr(a, b) => {
                let and = matches!(e.kind, ExprKind::AndAnd(..));
                let a = self.cond(a);
                let from = self.here();
                let (rhs, done) = (self.new_label("rhs"), self.new_label("done"));
                if and {
                    self.cond_br(&a, &rhs, &done);
                } else {
                    self.cond_br(&a, &done, &rhs);
                }
                self.label(&rhs);
                let b = self.cond(b);
                let b_block = self.here();
                self.label(&done);
                self.val(&format!("phi i1 [{}, %{from}], [{b}, %{b_block}]", !and))
            }
            ExprKind::TypeIs(x, t) => {
                let v = self.expr(x);
                let w = self.type_word(x.ty, &v);
                self.type_matches(&w, *t).0
            }
            _ => {
                let v = self.expr(e);
                self.val(&format!("icmp ne i8 {v}, 0"))
            }
        }
    }
    pub(crate) fn from_i1(&mut self, v: &str) -> String {
        self.val(&format!("zext i1 {v} to i8"))
    }

    pub(crate) fn expr(&mut self, e: &Expr) -> String {
        let outer = self.set_pos(e.pos);
        let v = self.expr_at(e);
        self.set_pos(outer);
        v
    }
    fn expr_at(&mut self, e: &Expr) -> String {
        let t = e.ty;
        match &e.kind {
            ExprKind::Zero => self.zero(t),
            ExprKind::Bool(b) => (*b as u8).to_string(),
            ExprKind::Int(i) => i.to_string(),
            ExprKind::Float(f) => hex(*f),
            ExprKind::Complex(r, i) => {
                let p = self.part(t);
                format!("{{{p} {}, {p} {}}}", hex(*r), hex(*i))
            }
            ExprKind::Str(s) => {
                let p = self.bytes(s);
                format!("{{ptr {p}, i64 {}}}", s.len())
            }
            ExprKind::Var(v) => self.load_var(*v),
            ExprKind::Field(x, i) if !x.is_place() => {
                let v = self.expr(x);
                if self.big(x.ty) {
                    let off = self.p.types.struct_layout(x.ty).0[*i];
                    let a = self.offset(&v, off);
                    return self.load(t, &a);
                }
                let ll = self.llty(x.ty);
                self.extract(&ll, &v, *i)
            }
            ExprKind::Global(_) | ExprKind::Deref(_) | ExprKind::Field(..) | ExprKind::Index(..) => {
                if let Some((a, shift)) = self.word_of_field(e) {
                    let w = self.val(&format!("load i64, ptr {a}, align 8"));
                    return self.from_word(&w, shift, t);
                }
                let a = self.addr(e);
                self.load(t, &a)
            }
            ExprKind::Addr(x) => {
                // Who knows for how long the address is needed.
                let temps = if x.is_place() { None } else { self.f.scoped.take() };
                let a = self.addr(x);
                self.f.scoped = temps.or(self.f.scoped.take());
                a
            }
            ExprKind::Func(f) => self.static_closure(*f),
            ExprKind::Closure(f) => self.make_closure(*f, e.mem),
            ExprKind::CodePtr(x) if matches!(x.kind, ExprKind::Func(_)) => {
                let ExprKind::Func(f) = x.kind else { unreachable!() };
                let code = self.symbol(f);
                self.val(&format!("ptrtoint ptr {code} to i64"))
            }
            ExprKind::CodePtr(x) => {
                let mut f = self.expr(x);
                // Func values are pointers, so an interface holds them directly.
                if self.p.types.is_interface(x.ty) {
                    f = self.extract("{ptr, ptr}", &f, 1);
                }
                let code = self.val(&format!("load ptr, ptr {f}"));
                self.val(&format!("ptrtoint ptr {code} to i64"))
            }
            ExprKind::Unary(UnOp::Not, _) | ExprKind::Compare(..) | ExprKind::IsNil(_) | ExprKind::AndAnd(..) | ExprKind::OrOr(..)
            | ExprKind::TypeIs(..) => {
                let c = self.cond(e);
                self.from_i1(&c)
            }
            ExprKind::Unary(op, x) => {
                let v = self.expr(x);
                let ll = self.llty(t);
                if *op == UnOp::Compl {
                    return self.val(&format!("xor {ll} {v}, -1"));
                }
                if self.p.types.is_complex(t) {
                    let (r, i) = self.parts(t, &v);
                    let p = self.part(t);
                    let r = self.val(&format!("fneg {p} {r}"));
                    let i = self.val(&format!("fneg {p} {i}"));
                    return self.aggregate(&ll, &[(p, &r), (p, &i)]);
                }
                if self.p.types.is_float(t) { self.val(&format!("fneg {ll} {v}")) } else { self.val(&format!("sub {ll} 0, {v}")) }
            }
            ExprKind::Binary(op, a, b) => {
                if let Some(v) = self.combined(e) {
                    return v;
                }
                let bt = b.ty;
                let (a, b) = (self.expr(a), self.expr(b));
                self.arith(*op, &a, t, &b, bt)
            }
            ExprKind::Concat(parts) => {
                let mut vals = vec![];
                for p in parts {
                    let v = self.expr(p);
                    vals.push(self.parts(t, &v));
                }
                let buf = self.buffer(e.mem, 32);
                let k = vals.len();
                if k <= 5 {
                    let mut args = String::new();
                    for (p, n) in &vals {
                        let v = self.aggregate("{ptr, i64}", &[("ptr", p), ("i64", n)]);
                        args += &format!(", {{ptr, i64}} {v}");
                    }
                    return self.val(&format!("call {{ptr, i64}} @\"runtime.concatstring{k}\"(ptr nest null, ptr {buf}{args}){}", self.effects(crate::Effects::Args)));
                }
                let arr = self.alloca_ll(&format!("[{k} x {{ptr, i64}}]"), 8);
                for (i, (p, n)) in vals.iter().enumerate() {
                    let a = self.offset(&arr, 16 * i as u64);
                    self.emit(&format!("store ptr {p}, ptr {a}"));
                    let a = self.offset(&arr, 16 * i as u64 + 8);
                    self.emit(&format!("store i64 {n}, ptr {a}"));
                }
                let k = k.to_string();
                let v = self.aggregate(SLICE, &[("ptr", &arr), ("i64", &k), ("i64", &k)]);
                self.val(&format!("call {{ptr, i64}} @\"runtime.concatstrings\"(ptr nest null, ptr {buf}, {SLICE} {v}){}", self.effects(crate::Effects::Args)))
            }
            ExprKind::Convert(x) => {
                let v = self.expr(x);
                self.conversion(&v, x.ty, t, e.mem)
            }
            ExprKind::ToIface(x) => {
                if let Some(d) = self.constant_literal(x) {
                    let w = if self.p.types.is_empty_interface(t) { self.rtype(x.ty) } else { self.itab(t, x.ty) };
                    return self.aggregate("{ptr, ptr}", &[("ptr", &w), ("ptr", &d)]);
                }
                let v = self.expr(x);
                self.to_iface(&v, x, t, e.mem)
            }
            ExprKind::Unpack(x) => {
                let v = self.expr(x);
                let w = self.type_word(x.ty, &v);
                let d = self.parts(x.ty, &v).1;
                let w = self.type_matches(&w, t).1;
                self.unpack(&d, &w, t)
            }
            ExprKind::Slice(x, parts) => self.slice(x, parts, t),
            ExprKind::Len(x) if matches!(&x.kind, ExprKind::Convert(y) if self.p.types.is_string(y.ty) && matches!(self.p.types.ukind(x.ty), Kind::Slice(_))
                && self.p.types.size_align(self.p.types.elem(x.ty)).0 == 4) => {
                // len([]rune(s)) counts without the slice (design/o3/11-small-ones.md). Oracle: walkLenCap.
                let ExprKind::Convert(y) = &x.kind else { unreachable!() };
                let v = self.expr(y);
                self.val(&format!("call i64 @\"runtime.countrunes\"(ptr nest null, {{ptr, i64}} {v}) memory(read)"))
            }
            ExprKind::Len(x) | ExprKind::Cap(x) => {
                let len = matches!(e.kind, ExprKind::Len(_));
                let v = self.expr(x);
                match self.p.types.ukind(x.ty) {
                    Kind::Slice(_) => self.extract(SLICE, &v, if len { 1 } else { 2 }),
                    Kind::Basic(_) => self.parts(x.ty, &v).1,
                    Kind::Chan(..) => self.val(&format!("call i64 @\"runtime.chan{}\"(ptr nest null, ptr {})", if len { "len" } else { "cap" }, null(&v))),
                    Kind::Map(..) => self.map_len(null(&v)),
                    k => unreachable!("len of {k:?}"),
                }
            }
            ExprKind::MakeComplex(r, i) => {
                let (r, i) = (self.expr(r), self.expr(i));
                let (ll, p) = (self.llty(t), self.part(t));
                self.aggregate(&ll, &[(p, &r), (p, &i)])
            }
            ExprKind::Real(x) | ExprKind::Imag(x) => {
                let v = self.expr(x);
                let p = self.parts(x.ty, &v);
                if matches!(e.kind, ExprKind::Real(_)) { p.0 } else { p.1 }
            }
            ExprKind::Buffer(size) => match e.mem {
                Storage::Caller(off) => self.offset("%p0", off),
                _ => {
                    self.f.frame_size += size;
                    self.alloca_ll(&format!("[{size} x i8]"), 8)
                }
            },
            ExprKind::New(x) => {
                let p = self.object(x.ty, e.mem);
                self.fill(&p, x);
                p
            }
            ExprKind::Aggregate(parts) => {
                if let Some(p) = self.literal(t, parts, false) {
                    return p;
                }
                let p = self.temp(t);
                let zero = self.zero(t);
                self.store(t, &zero, &p);
                self.fill(&p, e);
                if self.big(t) { p } else { self.load(t, &p) }
            }
            ExprKind::SliceLit(n, elems) => {
                let et = self.p.types.elem(t);
                let at = self.p.types.mk(Kind::Array(*n, et));
                let lit = self.literal(at, elems, e.mem == Storage::Shared);
                if let (Some(p), Storage::Shared) = (&lit, e.mem) {
                    let n = n.to_string();
                    return self.aggregate(SLICE, &[("ptr", p), ("i64", &n), ("i64", &n)]);
                }
                let p = self.object(at, e.mem);
                if let Some(lit) = lit {
                    self.store_new(at, &lit, &p);
                    let n = n.to_string();
                    return self.aggregate(SLICE, &[("ptr", &p), ("i64", &n), ("i64", &n)]);
                }
                let mut w = Words { end: self.p.types.size_align(at).0, ..Words::default() };
                self.fill_parts(&p, 0, at, elems, &mut w);
                self.flush(&p, &mut w);
                let n = n.to_string();
                self.aggregate(SLICE, &[("ptr", &p), ("i64", &n), ("i64", &n)])
            }
            ExprKind::MinMax { max, args } => {
                let ll = self.llty(t);
                let mut acc = self.expr(&args[0]);
                for a in &args[1..] {
                    let v = self.expr(a);
                    acc = if self.p.types.is_float(t) {
                        let s = if ll == "float" { "f32" } else { "f64" };
                        let f = if *max { "maximum" } else { "minimum" };
                        self.val(&format!("call {ll} @llvm.{f}.{s}({ll} {acc}, {ll} {v})"))
                    } else {
                        let c = self.compare(if *max { CmpOp::Gt } else { CmpOp::Lt }, &v, &acc, t);
                        self.val(&format!("select i1 {c}, {ll} {v}, {ll} {acc}"))
                    };
                }
                acc
            }
            ExprKind::PtrAdd(p, n) => {
                let nt = n.ty;
                let (p, n) = (self.expr(p), self.expr(n));
                let n = self.extend(&n, nt);
                self.val(&format!("getelementptr i8, ptr {}, i64 {n}", null(&p)))
            }
            ExprKind::UnsafeSlice(p, n) | ExprKind::UnsafeString(p, n) => {
                let slice = matches!(e.kind, ExprKind::UnsafeSlice(..));
                let nt = n.ty;
                let (p, n) = (self.expr(p), self.expr(n));
                let n = self.extend(&n, nt);
                let size = if slice { self.p.types.size_align(self.p.types.elem(t)).0 } else { 1 };
                let kind = if slice { size as i64 } else { -1 };
                let p = null(&p).to_string();
                // Nothing can overflow for less than 2^32 elements of moderate size at addresses of programs.
                let (check, ok) = (self.new_label("check"), self.new_label("ok"));
                let small = self.val(&format!("icmp ult i64 {n}, {}", if size < 1 << 15 { 1u64 << 32 } else { 0 }));
                let a = self.val(&format!("ptrtoint ptr {p} to i64"));
                let a = self.val(&format!("sub i64 {a}, 1"));
                let some = self.val(&format!("icmp ult i64 {a}, {}", 1u64 << 47));
                let fine = self.val(&format!("and i1 {small}, {some}"));
                self.cond_br(&fine, &ok, &check);
                self.label(&check);
                self.emit(&format!("call void @rt_unsafe_slice_check(ptr nest null, ptr {p}, i64 {n}, i64 {kind})"));
                self.label(&ok);
                if slice {
                    return self.aggregate(SLICE, &[("ptr", &p), ("i64", &n), ("i64", &n)]);
                }
                self.aggregate("{ptr, i64}", &[("ptr", &p), ("i64", &n)])
            }
            ExprKind::DataPtr(x) => {
                let v = self.expr(x);
                let p = self.parts(x.ty, &v);
                if self.p.types.is_interface(x.ty) { p.1 } else { p.0 }
            }
        }
    }

    /// The word that has a small field of a variable, and the position in bits. Variables that have no
    /// address for the program are read and written by words, as `flush` stores them: so LLVM
    /// keeps the words in registers, and processors need not wait for parts.
    pub(crate) fn word_of_field(&mut self, e: &Expr) -> Option<(String, u64)> {
        let (size, types) = (self.p.types.size_align(e.ty).0, &self.p.types);
        if !(1..8).contains(&size) || !(types.is_integer(e.ty) || matches!(types.basic(e.ty), Some(Basic::Bool | Basic::Float32))) {
            return None;
        }
        let (mut x, mut off) = (e, 0);
        while let ExprKind::Field(y, i) = &x.kind {
            off += types.struct_layout(y.ty).0[*i];
            x = y;
        }
        let ExprKind::Var(v) = x.kind else { return None };
        let word = off / 8 * 8;
        if !self.big(x.ty) || types.size_align(x.ty).1 < 8 || word + 8 > types.size_align(x.ty).0 || self.p.vars[v as usize].by_ref() {
            return None;
        }
        let crate::Loc::Stack { ptr, volatile: false } = self.loc(v) else { return None };
        Some((self.offset(&ptr, word), (off - word) * 8))
    }
    fn from_word(&mut self, w: &str, shift: u64, t: Ty) -> String {
        let bits = self.p.types.size_align(t).0 * 8;
        let w = if shift == 0 { w.to_string() } else { self.val(&format!("lshr i64 {w}, {shift}")) };
        let v = self.val(&format!("trunc i64 {w} to i{bits}"));
        if self.p.types.is_float(t) { self.val(&format!("bitcast i32 {v} to float")) } else { v }
    }
    /// Stores `v` to the field that `word_of_field` has found.
    pub(crate) fn store_field(&mut self, (a, shift): (String, u64), v: &str, t: Ty) {
        let bits = self.p.types.size_align(t).0 * 8;
        let v = if self.p.types.is_float(t) { self.val(&format!("bitcast float {v} to i32")) } else { v.to_string() };
        let v = self.val(&format!("zext i{bits} {v} to i64"));
        let v = if shift == 0 { v } else { self.val(&format!("shl i64 {v}, {shift}")) };
        let w = self.val(&format!("load i64, ptr {a}, align 8"));
        let rest = self.val(&format!("and i64 {w}, {}", !(((1u64 << bits) - 1) << shift) as i64));
        let w = self.val(&format!("or i64 {rest}, {v}"));
        self.emit(&format!("store i64 {w}, ptr {a}, align 8"));
    }

    /// The component type of a complex type.
    fn part(&self, t: Ty) -> &'static str {
        if self.p.types.basic(t) == Some(Basic::Complex64) { "float" } else { "double" }
    }

    fn map_len(&mut self, v: &str) -> String {
        // The count is the first word of the map.
        let (l, d) = (self.new_label("len"), self.new_label("done"));
        let c = self.val(&format!("icmp eq ptr {v}, null"));
        let from = self.here();
        self.cond_br(&c, &d, &l);
        self.label(&l);
        let n = self.val(&format!("load i64, ptr {v}"));
        self.label(&d);
        self.val(&format!("phi i64 [0, %{from}], [{n}, %{l}]"))
    }

    // ---- addresses

    /// The address of a place. Other expressions are copied to a temporary.
    pub(crate) fn addr(&mut self, e: &Expr) -> String {
        let outer = self.set_pos(e.pos);
        let v = self.addr_at(e);
        self.set_pos(outer);
        v
    }
    fn addr_at(&mut self, e: &Expr) -> String {
        match &e.kind {
            ExprKind::Var(v) => {
                // Plain reads are fine; assignments ask `is_volatile`.
                self.var_addr(*v).0
            }
            // Like gc, all zero-size objects share one address.
            ExprKind::Global(_) if self.p.types.size_align(e.ty).0 == 0 => "@rt_zerobase".into(),
            ExprKind::Global(g) => global_name(&self.p.globals[*g as usize]),
            ExprKind::Deref(x) => {
                let p = self.expr(x);
                self.check_pointer(x, &p);
                null(&p).to_string()
            }
            ExprKind::Field(x, i) => {
                let p = self.addr(x);
                let off = self.p.types.struct_layout(x.ty).0[*i];
                self.offset(&p, off)
            }
            ExprKind::Index(x, i) => {
                let signed = !self.p.types.is_unsigned(i.ty);
                let (p, n) = match *self.p.types.ukind(x.ty) {
                    Kind::Array(n, _) => (self.addr(x), n.to_string()),
                    _ => {
                        let v = self.expr(x);
                        self.parts(x.ty, &v)
                    }
                };
                let it = i.ty;
                let i = self.expr(i);
                let i = self.extend(&i, it);
                let c = if e.mem == Storage::Stack { "false".into() } else { self.val(&format!("icmp uge i64 {i}, {n}")) };
                self.check(&c, &format!("@rt_panic_index(ptr nest null, i64 {i}, i64 {n}, i8 zeroext {})", signed as u8));
                let ll = self.llty(e.ty);
                let inbounds = if p.starts_with('@') { "" } else { "inbounds " };
                let a = self.val(&format!("getelementptr {inbounds}{ll}, ptr {p}, i64 {i}"));
                self.derive(&p, &a);
                a
            }
            _ => {
                let v = self.expr(e);
                self.spill(e.ty, &v)
            }
        }
    }
    /// Is the place part of a result variable that recovery reads?
    pub(crate) fn is_volatile(&mut self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Var(v) => self.var_addr(*v).1,
            ExprKind::Field(x, _) => self.is_volatile(x),
            ExprKind::Index(x, _) => matches!(self.p.types.ukind(x.ty), Kind::Array(..)) && self.is_volatile(x),
            _ => false,
        }
    }

    /// Extends an integer of type `t` to 64 bits.
    pub(crate) fn extend(&mut self, v: &str, t: Ty) -> String {
        let ll = self.llty(t);
        if ll == "i64" {
            return v.to_string();
        }
        let op = if self.p.types.is_unsigned(t) { "zext" } else { "sext" };
        self.val(&format!("{op} {ll} {v} to i64"))
    }

    fn slice(&mut self, x: &Expr, parts: &[Option<Box<Expr>>; 3], t: Ty) -> String {
        let is_string = self.p.types.is_string(t);
        // Base pointer, length and capacity; `fixed` if the two agree.
        let v = self.expr(x);
        let (p, len, cap, fixed) = match *self.p.types.ukind(x.ty) {
            Kind::Pointer(a) => {
                let Kind::Array(n, _) = *self.p.types.ukind(a) else { unreachable!() };
                self.check_pointer(x, &v);
                (null(&v).to_string(), n.to_string(), n.to_string(), true)
            }
            Kind::Slice(_) => {
                let (p, n) = self.parts(x.ty, &v);
                let c = self.extract(SLICE, &v, 2);
                (p, n, c, false)
            }
            _ => {
                let (p, n) = self.parts(x.ty, &v);
                (p, n.clone(), n, true)
            }
        };
        let mut idx = vec![];
        let unsigned = [0, 1, 2].map(|i| parts[i].as_ref().is_some_and(|p| self.p.types.is_unsigned(p.ty)));
        for p in parts {
            idx.push(p.as_ref().map(|p| {
                let v = self.expr(p);
                self.extend(&v, p.ty)
            }));
        }
        let check = |g: &mut Emit, i: &str, n: &str, kind: u8, which: usize| {
            let kind = kind | (unsigned[which] as u8) << 3;
            let c = g.val(&format!("icmp ugt i64 {i}, {n}"));
            g.check(&c, &format!("@rt_panic_slice(ptr nest null, i64 {i}, i64 {n}, i32 {kind})"));
        };
        let mut max = cap.clone();
        if let Some(k) = &idx[2] {
            check(self, k, &cap, if fixed { 5 } else { 3 }, 2);
            max = k.clone();
        }
        let hi = match &idx[1] {
            Some(j) => {
                check(self, j, &max, if idx[2].is_some() { 4 } else { fixed as u8 }, 1);
                j.clone()
            }
            None => len,
        };
        let lo = idx[0].clone().unwrap_or("0".into());
        if idx[0].is_some() {
            check(self, &lo, &hi, if idx[2].is_some() { 6 } else { 2 }, 0);
        }
        let size = if is_string { 1 } else { self.p.types.size_align(self.p.types.elem(t)).0 };
        // Facts for LLVM (design/o3/08-length-facts.md): all operands are in [0, 2^63), lo <= hi is checked, and lo <= max too when
        // hi or max was given; for s[lo:] it would rest on len <= cap.
        let checked = idx[1].is_some() || idx[2].is_some() || fixed;
        let newlen = self.val(&format!("sub nuw nsw i64 {hi}, {lo}"));
        let newcap = self.val(&format!("sub {}nsw i64 {max}, {lo}", if checked { "nuw " } else { "" }));
        // An empty result keeps the base, so it never points past the object.
        let off = self.val(&format!("mul nuw i64 {lo}, {size}"));
        let z = self.val(&format!("icmp eq i64 {}, 0", if is_string { &newlen } else { &newcap }));
        let off = self.val(&format!("select i1 {z}, i64 0, i64 {off}"));
        let inbounds = if p.starts_with('@') { "" } else { "inbounds " };
        let q = self.val(&format!("getelementptr {inbounds}i8, ptr {p}, i64 {off}"));
        if is_string {
            return self.aggregate("{ptr, i64}", &[("ptr", &q), ("i64", &newlen)]);
        }
        self.aggregate(SLICE, &[("ptr", &q), ("i64", &newlen), ("i64", &newcap)])
    }

    /// Read-only data with the contents of a literal, if all of it is constant, and if it is `wanted` or a
    /// copy is better than many stores.
    fn literal(&mut self, t: Ty, parts: &[(i64, Expr)], wanted: bool) -> Option<String> {
        let size = self.p.types.size_align(t).0;
        if size == 0 || !wanted && (size <= 64 || parts.len() <= 4) || !self.big(t) && !wanted {
            return None;
        }
        let parts = parts.iter().map(|(i, x)| Some((*i, x.data()?))).collect::<Option<_>>()?;
        let (ll, init) = self.global_init(&[], t, &Data::Aggregate(parts));
        let name = format!("@lit.{:032x}", crate::hash128(format!("{ll} {init}").as_bytes()));
        if !self.defined.contains(&name) {
            let align = self.p.types.size_align(t).1.max(8);
            self.define(&name, "constant ", &format!("{ll} {init}, align {align}"));
        }
        Some(name)
    }
    /// Read-only memory for the data word of an interface holding a literal of constants (design/o3/09-constant-literals-in-interfaces.md).
    fn constant_literal(&mut self, x: &Expr) -> Option<String> {
        let t = x.ty;
        let mut e = x;
        while let ExprKind::Convert(y) = &e.kind {
            e = y;
        }
        let ExprKind::Aggregate(parts) = &e.kind else { return None };
        let size = self.p.types.size_align(t).0;
        if size == 0 || size > crate::MAX_COPY || self.p.types.is_interface(t) || self.p.types.is_direct(t) || self.p.types.size_align(e.ty).0 != size {
            return None;
        }
        let zero = |p: &Expr| match p.data() {
            Some(Data::Zero) => true,
            Some(Data::Int(i)) => i == 0.into(),
            _ => false,
        };
        if parts.iter().all(|(_, p)| zero(p)) {
            self.zero_size = self.zero_size.max(size);
            return Some("@go.zero".into());
        }
        self.literal(t, parts, true)
    }
    /// Stores a value into new, zeroed memory, building aggregates in place.
    fn fill(&mut self, p: &str, e: &Expr) {
        let mut w = Words { end: self.p.types.size_align(e.ty).0, ..Words::default() };
        self.fill_at(p, 0, e, &mut w);
        self.flush(p, &mut w);
    }
    fn fill_at(&mut self, p: &str, off: u64, e: &Expr, w: &mut Words) {
        match &e.kind {
            ExprKind::Zero => {}
            ExprKind::Aggregate(parts) => {
                if let Some(lit) = self.literal(e.ty, parts, false) {
                    let (a, size) = (self.offset(p, off), self.p.types.size_align(e.ty).0);
                    w.done.extend([off / 8 * 8, (off + size - 1) / 8 * 8]);
                    return self.store_new(e.ty, &lit, &a);
                }
                self.fill_parts(p, off, e.ty, parts, w)
            }
            _ => {
                let mut v = self.expr(e);
                let (size, word) = (self.p.types.size_align(e.ty).0, off / 8 * 8);
                let float = self.p.types.basic(e.ty) == Some(Basic::Float32);
                let small = size < 8 && (self.p.types.is_integer(e.ty) || self.p.types.basic(e.ty) == Some(Basic::Bool) || float);
                if !small || word != w.at {
                    self.flush(p, w);
                }
                if small {
                    if float {
                        v = self.val(&format!("bitcast float {v} to i32"));
                    }
                    w.at = word;
                    w.parts.push((off, size, v));
                } else {
                    let a = self.offset(p, off);
                    self.store_new(e.ty, &v, &a);
                    if size > 0 {
                        w.done.extend([word, (off + size - 1) / 8 * 8]);
                    }
                }
            }
        }
    }
    fn fill_parts(&mut self, p: &str, start: u64, t: Ty, parts: &[(i64, Expr)], w: &mut Words) {
        let offs = match *self.p.types.ukind(t) {
            Kind::Struct(_) => Some(self.p.types.struct_layout(t).0),
            _ => None,
        };
        for (i, x) in parts {
            let off = match &offs {
                Some(o) => o[*i as usize],
                None => *i as u64 * self.p.types.size_align(x.ty).0,
            };
            self.fill_at(p, start + off, x, w);
        }
    }
    /// Stores small fields of a word together, with the zeros around them. Who copies the value next
    /// reads the whole word, for which the processor waits if it was stored in parts.
    fn flush(&mut self, p: &str, w: &mut Words) {
        let parts = std::mem::take(&mut w.parts);
        let Some(last) = parts.iter().map(|x| x.0 + x.1).max() else { return };
        let width = [8, 4, 2].into_iter().find(|n| w.at + n <= w.end).filter(|n| w.at + n >= last);
        let Some(n) = width.filter(|_| w.done.insert(w.at)) else {
            for (off, size, v) in parts {
                let a = self.offset(p, off);
                self.emit(&format!("store i{} {v}, ptr {a}, align {size}", 8 * size));
            }
            return;
        };
        let mut sum = "0".to_string();
        for (off, size, v) in parts {
            let mut v = if size == n { v } else { self.val(&format!("zext i{} {v} to i{}", 8 * size, 8 * n)) };
            if off > w.at {
                v = self.val(&format!("shl i{} {v}, {}", 8 * n, 8 * (off - w.at)));
            }
            sum = self.val(&format!("or i{} {sum}, {v}", 8 * n));
        }
        let a = self.offset(p, w.at);
        self.emit(&format!("store i{} {sum}, ptr {a}, align {n}", 8 * n));
    }

    // ---- interfaces

    /// The dynamic type word of an interface value.
    pub(crate) fn type_word(&mut self, t: Ty, v: &str) -> String {
        let (w, _) = self.parts(t, v);
        if self.p.types.is_empty_interface(t) {
            return w;
        }
        let (a, b) = (self.new_label("itab"), self.new_label("type"));
        let c = self.val(&format!("icmp eq ptr {w}, null"));
        let from = self.here();
        self.cond_br(&c, &b, &a);
        self.label(&a);
        let t = self.offset(&w, 8);
        let t = self.val(&format!("load ptr, ptr {t}, !invariant.load !{{}}, !nonnull !{{}}, !noundef !{{}}"));
        self.label(&b);
        self.val(&format!("phi ptr [null, %{from}], [{t}, %{a}]"))
    }

    fn to_iface(&mut self, v: &str, x: &Expr, to: Ty, mem: Storage) -> String {
        let from = x.ty;
        let empty = self.p.types.is_empty_interface(to);
        if self.p.types.is_interface(from) {
            let mut w = self.type_word(from, v);
            let (_, d) = self.parts(from, v);
            if !empty {
                let rt = self.rtype(to);
                w = self.find_itab(&rt, &w);
            }
            return self.aggregate("{ptr, ptr}", &[("ptr", &w), ("ptr", &d)]);
        }
        let w = if empty { self.rtype(from) } else { self.itab(to, from) };
        let d = if self.p.types.is_direct(from) {
            self.direct_word(from, v)
        } else {
            self.iface_data(v, x, mem)
        };
        self.aggregate("{ptr, ptr}", &[("ptr", &w), ("ptr", &d)])
    }
    /// The address of a copy of the value that nothing modifies. Oracle: dataWord in
    /// cmd/compile/internal/walk/convert.go.
    fn iface_data(&mut self, v: &str, x: &Expr, mem: Storage) -> String {
        let t = x.ty;
        let (size, align) = self.p.types.size_align(t);
        if size == 0 {
            return "@rt_zerobase".into();
        }
        if v == "zeroinitializer" || v == "@go.zero" {
            self.zero_size = self.zero_size.max(size);
            return "@go.zero".into();
        }
        let ll = self.llty(t);
        if x.is_const() && !self.big(t) {
            let name = format!("@const.{:032x}", crate::hash128(format!("{ll} {v}").as_bytes()));
            if !self.defined.contains(&name) {
                self.define(&name, "constant ", &format!("{ll} {v}, align {}", align.max(8)));
            }
            return name;
        }
        if size == 1 {
            let p = self.spill(t, v);
            let i = self.val(&format!("load i8, ptr {p}"));
            let i = self.val(&format!("zext i8 {i} to i64"));
            return self.val(&format!("getelementptr i64, ptr @rt_small_ints, i64 {i}"));
        }
        if let Storage::Caller(_) = mem {
            let p = self.object(t, mem);
            self.store(t, v, &p);
            return p;
        }
        if mem == Storage::Stack {
            let p = self.alloca(t);
            self.store(t, v, &p);
            return p;
        }
        let pointers = self.p.types.has_pointers(t);
        match self.p.types.ukind(t) {
            Kind::Basic(Basic::String) => {
                self.val(&format!("call ptr @\"runtime.convTstring\"(ptr nest null, {{ptr, i64}} {v}){}", self.effects(crate::Effects::Hidden)))
            }
            Kind::Slice(_) => {
                self.val(&format!("call ptr @\"runtime.convTslice\"(ptr nest null, {SLICE} {v}){}", self.effects(crate::Effects::Hidden)))
            }
            _ if !pointers && size == align && size <= 8 => {
                let bits = size * 8;
                let p = self.spill(t, v);
                let i = self.val(&format!("load i{bits}, ptr {p}, align {align}"));
                self.val(&format!("call ptr @\"runtime.convT{bits}\"(ptr nest null, i{bits} {i}){}", self.effects(crate::Effects::Hidden)))
            }
            _ => {
                let p = self.new_object(t);
                self.store_new(t, v, &p);
                p
            }
        }
    }
    /// A buffer in the frame for a result that may be small, or null.
    fn buffer(&mut self, mem: Storage, size: usize) -> String {
        if mem == Storage::Stack { self.alloca_ll(&format!("[{size} x i8]"), 8) } else { "null".into() }
    }

    /// Tests whether a dynamic type word matches `t`, and the first word an
    /// interface value of type `t` would have.
    pub(crate) fn type_matches(&mut self, word: &str, t: Ty) -> (String, String) {
        if self.p.types.is_empty_interface(t) {
            return (self.val(&format!("icmp ne ptr {word}, null")), word.to_string());
        }
        let rt = self.rtype(t);
        if self.p.types.is_interface(t) {
            let i = self.find_itab(&rt, word);
            return (self.val(&format!("icmp ne ptr {i}, null")), i);
        }
        (self.val(&format!("icmp eq ptr {word}, {rt}")), word.to_string())
    }
    /// The itab for an interface type and a dynamic type, or null: a probe of the cache of this place, an `abi.TypeAssert` whose table
    /// runtime.typeAssert fills (design/o3/04-assertion-caches.md). Oracle: dottype1 in cmd/compile/internal/ssagen/ssa.go.
    fn find_itab(&mut self, interface: &str, word: &str) -> String {
        self.f.sites += 1;
        let site = format!("@itab.{:x}.{}", crate::hash128(self.p.funcs[self.f.id as usize].symbol.as_bytes()), self.f.sites);
        self.define(&site, "global ", &format!("{{ptr, ptr, i8}} {{ptr @itab.empty, ptr {interface}, i8 1}}, align 8"));
        self.assert_sites.push(site.clone());
        let [nil, probe, check, hit, next, step, slow, done] = ["nil", "probe", "check", "hit", "next", "step", "slow", "done"].map(|l| self.new_label(l));
        let none = self.val(&format!("icmp eq ptr {word}, null"));
        self.cond_br(&none, &nil, &probe);
        self.label(&nil);
        self.br(&done);
        self.label(&probe);
        let c = self.val(&format!("load atomic ptr, ptr {site} acquire, align 8"));
        let mask = self.val(&format!("load i64, ptr {c}, align 8"));
        let h = self.offset(word, 16);
        let h = self.val(&format!("load i32, ptr {h}, align 4"));
        let h = self.val(&format!("zext i32 {h} to i64"));
        let first = self.val(&format!("and i64 {h}, {mask}"));
        // The phi names the block that enters the loop, which is this one only if no stores were flushed above.
        let enter = self.new_label("enter");
        self.label(&enter);
        self.br(&check);
        self.label(&check);
        self.f.tmp += 2;
        let (i, n) = (format!("%t{}", self.f.tmp - 1), format!("%t{}", self.f.tmp));
        self.emit(&format!("{i} = phi i64 [{first}, %{enter}], [{n}, %{step}]"));
        let e = self.val(&format!("getelementptr {{ptr, ptr}}, ptr {c}, i64 {i}"));
        let e = self.offset(&e, 8);
        let t = self.val(&format!("load ptr, ptr {e}, align 8"));
        let same = self.val(&format!("icmp eq ptr {t}, {word}"));
        self.cond_br(&same, &hit, &next);
        self.label(&next);
        let empty = self.val(&format!("icmp eq ptr {t}, null"));
        self.cond_br(&empty, &slow, &step);
        self.label(&step);
        let k = self.val(&format!("add i64 {i}, 1"));
        self.emit(&format!("{n} = and i64 {k}, {mask}"));
        self.br(&check);
        self.label(&hit);
        let f = self.offset(&e, 8);
        let cached = self.val(&format!("load ptr, ptr {f}, align 8"));
        self.br(&done);
        self.label(&slow);
        let found = self.val(&format!("call ptr @\"runtime.typeAssert\"(ptr nest null, ptr {site}, ptr {word}){}", self.effects(crate::Effects::Args)));
        self.br(&done);
        self.label(&done);
        self.val(&format!("phi ptr [null, %{nil}], [{cached}, %{hit}], [{found}, %{slow}]"))
    }
    /// The value of type `t` in an interface known to hold it.
    pub(crate) fn unpack(&mut self, data: &str, word: &str, t: Ty) -> String {
        if self.p.types.is_interface(t) {
            return self.aggregate("{ptr, ptr}", &[("ptr", word), ("ptr", data)]);
        }
        if self.p.types.is_direct(t) { self.from_direct(t, data) } else { self.load(t, data) }
    }
    /// The interface data word holding a value of a direct type.
    fn direct_word(&mut self, t: Ty, v: &str) -> String {
        if self.llty(t) == "ptr" {
            return null(v).to_string();
        }
        let p = self.spill(t, v);
        self.val(&format!("load ptr, ptr {p}"))
    }
    fn from_direct(&mut self, t: Ty, word: &str) -> String {
        if self.llty(t) == "ptr" {
            return word.to_string();
        }
        let p = self.spill(Basic::UnsafePointer.ty(), word);
        self.load(t, &p)
    }

    // ---- operators

    fn arith(&mut self, op: BinOp, a: &str, t: Ty, b: &str, bt: Ty) -> String {
        let ll = self.llty(t);
        let types = &self.p.types;
        if types.is_complex(t) {
            return self.complex(op, a, b, t);
        }
        if types.is_float(t) {
            let o = self.float_op(op);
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
                self.check(&z, "@rt_panic_divide(ptr nest null)");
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
                if !self.p.types.is_unsigned(bt) {
                    let c = self.val(&format!("icmp slt i64 {n}, 0"));
                    self.check(&c, "@rt_panic_shift(ptr nest null)");
                }
                let w = self.p.types.size_align(t).0 * 8;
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
        };
        self.val(&format!("{o} {ll} {a}, {b}"))
    }

    /// From level 3 on, as with gc, a product and a sum may be fused, also across assignments. The
    /// specification of Go permits that unless a conversion is in between, see `rounded`.
    fn float_op(&self, op: BinOp) -> &'static str {
        match (op, self.level >= 3) {
            (BinOp::Add, true) => "fadd contract",
            (BinOp::Sub, true) => "fsub contract",
            (BinOp::Mul, true) => "fmul contract",
            (BinOp::Add, false) => "fadd",
            (BinOp::Sub, false) => "fsub",
            (BinOp::Mul, false) => "fmul",
            _ => "fdiv",
        }
    }
    /// The result of an explicit conversion, which has the precision of its type.
    fn rounded(&mut self, ll: &str, v: &str) -> String {
        if self.level < 3 {
            return v.to_string();
        }
        let s = if ll == "float" { "f32" } else { "f64" };
        self.val(&format!("call {ll} @llvm.arithmetic.fence.{s}({ll} {v})"))
    }

    fn complex(&mut self, op: BinOp, a: &str, b: &str, t: Ty) -> String {
        let (ll, p) = (self.llty(t), self.part(t));
        let ((ar, ai), (br, bi)) = (self.parts(t, a), self.parts(t, b));
        let mut f = |o, x: &str, y: &str| {
            let o = self.float_op(o);
            self.val(&format!("{o} {p} {x}, {y}"))
        };
        let (r, i) = match op {
            BinOp::Add => (f(op, &ar, &br), f(op, &ai, &bi)),
            BinOp::Sub => (f(op, &ar, &br), f(op, &ai, &bi)),
            BinOp::Mul => {
                let (rr, ii, ri, ir) = (f(op, &ar, &br), f(op, &ai, &bi), f(op, &ar, &bi), f(op, &ai, &br));
                (f(BinOp::Sub, &rr, &ii), f(BinOp::Add, &ri, &ir))
            }
            BinOp::Div => {
                // runtime/complex.go works on complex128.
                let mut args = vec![];
                for x in [&ar, &ai, &br, &bi] {
                    args.push(if p == "float" { self.val(&format!("fpext float {x} to double")) } else { x.clone() });
                }
                let d = self.val(&format!(
                    "call {{double, double}} @rt_complex_div(double {}, double {}, double {}, double {})",
                    args[0], args[1], args[2], args[3]
                ));
                let mut out = vec![];
                for i in 0..2 {
                    let x = self.extract("{double, double}", &d, i);
                    out.push(if p == "float" { self.val(&format!("fptrunc double {x} to float")) } else { x });
                }
                (out[0].clone(), out[1].clone())
            }
            _ => unreachable!(),
        };
        self.aggregate(&ll, &[(p, &r), (p, &i)])
    }

    /// Compares two values of type `t`; yields i1.
    pub(crate) fn compare(&mut self, op: CmpOp, a: &str, b: &str, t: Ty) -> String {
        let eq = matches!(op, CmpOp::Eq | CmpOp::Ne);
        let negate = |g: &mut Emit, v: String| if op == CmpOp::Ne { g.val(&format!("xor i1 {v}, true")) } else { v };
        let ll = self.llty(t);
        let types = &self.p.types;
        if types.is_interface(t) {
            let (w1, w2) = (self.type_word(t, a), self.type_word(t, b));
            let (d1, d2) = (self.parts(t, a).1, self.parts(t, b).1);
            let (l, d) = (self.new_label("cmp"), self.new_label("done"));
            let same = self.val(&format!("icmp eq ptr {w1}, {w2}"));
            let from = self.here();
            self.cond_br(&same, &l, &d);
            self.label(&l);
            // Without the interpreter (design/o3/10-equal-functions.md): nil, then values in the data word, then the type's function.
            let [nonnil, comparable, direct, func, none, after] = ["nonnil", "comparable", "direct", "func", "none", "after"].map(|x| self.new_label(x));
            let nil = self.val(&format!("icmp eq ptr {w1}, null"));
            self.cond_br(&nil, &after, &nonnil);
            self.label(&nonnil);
            let eq = self.offset(&w1, 24);
            let eq = self.val(&format!("load ptr, ptr {eq}, align 8"));
            let missing = self.val(&format!("icmp eq ptr {eq}, null"));
            self.cond_br(&missing, &none, &comparable);
            self.label(&none);
            // Panics: the type is not comparable. The panic leaves by returning (to code that unwinds), so the result is used.
            let r0 = self.val(&format!("call i8 @rt_iface_eq(ptr {w1}, ptr {d1}, ptr {w2}, ptr {d2})"));
            let r0 = self.val(&format!("icmp ne i8 {r0}, 0"));
            self.br(&after);
            self.label(&comparable);
            let f = self.offset(&w1, 20);
            let f = self.val(&format!("load i8, ptr {f}, align 4"));
            let f = self.val(&format!("and i8 {f}, 32"));
            let is_direct = self.val(&format!("icmp ne i8 {f}, 0"));
            self.cond_br(&is_direct, &direct, &func);
            self.label(&direct);
            let r1 = self.val(&format!("icmp eq ptr {d1}, {d2}"));
            self.br(&after);
            self.label(&func);
            let code = self.val(&format!("load ptr, ptr {eq}, align 8"));
            let r2 = self.val(&format!("call i8 {code}(ptr nest {eq}, ptr {d1}, ptr {d2})"));
            let r2 = self.val(&format!("icmp ne i8 {r2}, 0"));
            self.br(&after);
            self.label(&after);
            let r = self.val(&format!("phi i1 [true, %{l}], [{r0}, %{none}], [{r1}, %{direct}], [{r2}, %{func}]"));
            let r_from = after.clone();
            self.br(&d);
            self.label(&d);
            let c = self.val(&format!("phi i1 [false, %{from}], [{r}, %{r_from}]"));
            return negate(self, c);
        }
        if types.is_string(t) {
            let ((p, n), (q, m)) = (self.parts(t, a), self.parts(t, b));
            if eq {
                let same = self.val(&format!("icmp eq i64 {n}, {m}"));
                let (l, d) = (self.new_label("cmp"), self.new_label("done"));
                let from = self.here();
                self.cond_br(&same, &l, &d);
                self.label(&l);
                let r = self.val(&format!("call i32 @memcmp(ptr {p}, ptr {q}, i64 {m})"));
                let r = self.val(&format!("icmp eq i32 {r}, 0"));
                self.label(&d);
                let c = self.val(&format!("phi i1 [false, %{from}], [{r}, %{l}]"));
                return negate(self, c);
            }
            let r = self.val(&format!("call i32 @rt_strcmp(ptr {p}, i64 {n}, ptr {q}, i64 {m})"));
            return self.val(&format!("icmp {} i32 {r}, 0", predicate(op, false)));
        }
        if types.is_complex(t) {
            let p = self.part(t);
            let ((ar, ai), (br, bi)) = (self.parts(t, a), self.parts(t, b));
            let r = self.val(&format!("fcmp oeq {p} {ar}, {br}"));
            let i = self.val(&format!("fcmp oeq {p} {ai}, {bi}"));
            let c = self.val(&format!("and i1 {r}, {i}"));
            return negate(self, c);
        }
        if types.is_float(t) {
            let p = match op {
                CmpOp::Eq => "oeq",
                CmpOp::Ne => "une",
                CmpOp::Lt => "olt",
                CmpOp::Le => "ole",
                CmpOp::Gt => "ogt",
                CmpOp::Ge => "oge",
            };
            return self.val(&format!("fcmp {p} {ll} {a}, {b}"));
        }
        if matches!(types.ukind(t), Kind::Struct(_) | Kind::Array(..)) {
            let (p, q) = (self.spill(t, a), self.spill(t, b));
            let mut parts = vec![];
            if self.equal_parts(t, 0, &mut parts) {
                let c = self.compare_parts(&p, &q, parts);
                return negate(self, c);
            }
            let rt = self.rtype(t);
            let r = self.val(&format!("call i8 @rt_eq(ptr {rt}, ptr {p}, ptr {q})"));
            let c = self.val(&format!("icmp ne i8 {r}, 0"));
            return negate(self, c);
        }
        let unsigned = types.is_unsigned(t);
        self.val(&format!("icmp {} {ll} {a}, {b}", predicate(op, unsigned)))
    }

    /// Compares an interface value with a concrete one, without putting the latter in an
    /// interface. Oracle: walkCompare in cmd/compile/internal/walk/compare.go.
    fn compare_mixed(&mut self, op: CmpOp, i: &str, it: Ty, c: &str, t: Ty) -> String {
        let w = self.type_word(it, i);
        let d = self.parts(it, i).1;
        let rt = self.rtype(t);
        let same = self.val(&format!("icmp eq ptr {w}, {rt}"));
        let (l, done) = (self.new_label("cmp"), self.new_label("done"));
        let from = self.here();
        self.cond_br(&same, &l, &done);
        self.label(&l);
        let u = self.unpack(&d, &w, t);
        let r = self.compare(CmpOp::Eq, &u, c, t);
        let to = self.here();
        self.label(&done);
        let r = self.val(&format!("phi i1 [false, %{from}], [{r}, %{to}]"));
        if op == CmpOp::Ne { self.val(&format!("xor i1 {r}, true")) } else { r }
    }

    /// Lists what has to be equal in a struct or array, by offset: memory, then other fields.
    /// Returns false if there is too much for inline code, or an interface, whose comparison can
    /// panic. Oracle: cmd/compile/internal/compare.
    pub(crate) fn equal_parts(&self, t: Ty, off: u64, out: &mut Vec<(u64, Part)>) -> bool {
        const MAX: usize = 4;
        let types = &self.p.types;
        let size = types.size_align(t).0;
        if size == 0 {
            return true;
        }
        if self.regular_memory(t) {
            match out.last_mut() {
                Some((o, Part::Memory(n))) if *o + *n == off => *n += size,
                _ => out.push((off, Part::Memory(size))),
            }
            return out.len() <= MAX;
        }
        match types.ukind(t) {
            Kind::Struct(f) => {
                let offs = types.struct_layout(t).0;
                f.iter().zip(offs).filter(|(f, _)| types::unqualified(&f.name) != "_").all(|(f, o)| self.equal_parts(f.ty, off + o, out))
            }
            Kind::Array(n, e) if *n <= MAX as i64 => {
                let size = types.size_align(*e).0;
                (0..*n as u64).all(|i| self.equal_parts(*e, off + i * size, out))
            }
            Kind::Basic(_) => {
                out.push((off, Part::Value(t)));
                out.len() <= MAX
            }
            _ => false,
        }
    }
    pub(crate) fn compare_parts(&mut self, p: &str, q: &str, mut parts: Vec<(u64, Part)>) -> String {
        // Strings last.
        parts.sort_by_key(|x| matches!(x.1, Part::Value(t) if self.p.types.is_string(t)));
        let (no, done) = (self.new_label("differ"), self.new_label("done"));
        // The lengths of all strings before the bytes of any, as gc: the bytes need not be readable if a length differs.
        let strings: Vec<u64> = parts.iter().filter(|x| matches!(x.1, Part::Value(t) if self.p.types.is_string(t))).map(|x| x.0).collect();
        if strings.len() > 1 {
            for off in strings {
                let (a, b) = (self.offset(p, off + 8), self.offset(q, off + 8));
                let a = self.val(&format!("load i64, ptr {a}, align 8"));
                let b = self.val(&format!("load i64, ptr {b}, align 8"));
                let c = self.val(&format!("icmp eq i64 {a}, {b}"));
                let next = self.new_label("equal");
                self.cond_br(&c, &next, &no);
                self.label(&next);
            }
        }
        for (off, part) in parts {
            let (a, b) = (self.offset(p, off), self.offset(q, off));
            let c = match part {
                Part::Memory(n) => {
                    let r = self.val(&format!("call i32 @memcmp(ptr {a}, ptr {b}, i64 {n})"));
                    self.val(&format!("icmp eq i32 {r}, 0"))
                }
                Part::Value(t) => {
                    let (a, b) = (self.load(t, &a), self.load(t, &b));
                    self.compare(CmpOp::Eq, &a, &b, t)
                }
            };
            let next = self.new_label("equal");
            self.cond_br(&c, &next, &no);
            self.label(&next);
        }
        let from = self.here();
        self.br(&done);
        self.label(&no);
        self.label(&done);
        self.val(&format!("phi i1 [true, %{from}], [false, %{no}]"))
    }

    // ---- explicit conversions

    fn conversion(&mut self, v: &str, from: Ty, to: Ty, mem: Storage) -> String {
        let types = &self.p.types;
        let numeric = |t| types.is_integer(t) || types.is_float(t);
        if numeric(from) && numeric(to) {
            return self.numeric(v, from, to);
        }
        let name = |g: &Emit, e: Ty| if g.p.types.basic(e) == Some(Basic::Uint8) { "bytes" } else { "runes" };
        match (types.ukind(from).clone(), types.ukind(to).clone()) {
            (Kind::Basic(Basic::Complex64), Kind::Basic(Basic::Complex128)) | (Kind::Basic(Basic::Complex128), Kind::Basic(Basic::Complex64)) => {
                let (r, i) = self.parts(from, v);
                let (f, t) = (self.part(from), self.part(to));
                let op = if t == "double" { "fpext" } else { "fptrunc" };
                let r = self.val(&format!("{op} {f} {r} to {t}"));
                let i = self.val(&format!("{op} {f} {i} to {t}"));
                let ll = self.llty(to);
                self.aggregate(&ll, &[(t, &r), (t, &i)])
            }
            (Kind::Basic(Basic::String), Kind::Slice(e)) => {
                let (p, n) = self.parts(from, v);
                if mem == Storage::Shared {
                    // Not nil, even for the empty string.
                    let nil = self.val(&format!("icmp eq ptr {p}, null"));
                    let p = self.val(&format!("select i1 {nil}, ptr @rt_zerobase, ptr {p}"));
                    return self.aggregate(SLICE, &[("ptr", &p), ("i64", &n), ("i64", &n)]);
                }
                let bytes = name(self, e) == "bytes";
                let buf = self.buffer(mem, if bytes { 32 } else { 128 });
                let f = if bytes { "stringtoslicebyte" } else { "stringtoslicerune" };
                self.val(&format!("call {SLICE} @\"runtime.{f}\"(ptr nest null, ptr {buf}, {{ptr, i64}} {v})"))
            }
            (Kind::Slice(e), Kind::Basic(Basic::String)) => {
                let (p, n) = self.parts(from, v);
                if mem == Storage::Shared {
                    return self.aggregate("{ptr, i64}", &[("ptr", &p), ("i64", &n)]);
                }
                let buf = self.buffer(mem, 32);
                if name(self, e) == "bytes" {
                    return self.val(&format!("call {{ptr, i64}} @\"runtime.slicebytetostring\"(ptr nest null, ptr {buf}, ptr {p}, i64 {n}){}", self.effects(crate::Effects::Args)));
                }
                self.val(&format!("call {{ptr, i64}} @\"runtime.slicerunetostring\"(ptr nest null, ptr {buf}, {SLICE} {v}){}", self.effects(crate::Effects::Args)))
            }
            (Kind::Basic(b), Kind::Basic(Basic::String)) if b.int_info().is_some() => {
                let x = self.extend(v, from);
                let buf = self.buffer(mem, 4);
                self.val(&format!("call {{ptr, i64}} @\"runtime.intstring\"(ptr nest null, ptr {buf}, i64 {x}){}", self.effects(crate::Effects::Args)))
            }
            (Kind::Basic(Basic::Complex64 | Basic::Complex128), Kind::Basic(Basic::Complex64 | Basic::Complex128)) => {
                let (r, i) = self.parts(from, v);
                let p = self.part(to);
                let (r, i) = (self.rounded(p, &r), self.rounded(p, &i));
                let ll = self.llty(to);
                self.aggregate(&ll, &[(p, &r), (p, &i)])
            }
            (Kind::Basic(Basic::Uintptr), Kind::Basic(Basic::UnsafePointer)) => self.val(&format!("inttoptr i64 {v} to ptr")),
            (Kind::Basic(Basic::UnsafePointer), Kind::Basic(Basic::Uintptr)) => self.val(&format!("ptrtoint ptr {} to i64", null(v))),
            (Kind::Slice(_), k @ (Kind::Array(..) | Kind::Pointer(_))) => {
                let arr = if let Kind::Pointer(a) = k { a } else { to };
                let Kind::Array(n, _) = *self.p.types.ukind(arr) else { unreachable!() };
                let (p, len) = self.parts(from, v);
                let c = self.val(&format!("icmp slt i64 {len}, {n}"));
                self.check(&c, &format!("@rt_panic_to_array(ptr nest null, i64 {len}, i64 {n})"));
                if matches!(k, Kind::Pointer(_)) {
                    p
                } else if n == 0 {
                    self.zero(to)
                } else {
                    self.load(to, &p)
                }
            }
            // Interface data of a direct type.
            (Kind::Basic(Basic::UnsafePointer), Kind::Array(..) | Kind::Struct(_)) => self.from_direct(to, v),
            // Same representation.
            _ => v.to_string(),
        }
    }

    fn numeric(&mut self, v: &str, from: Ty, to: Ty) -> String {
        let (fl, tl) = (self.llty(from), self.llty(to));
        let types = &self.p.types;
        let (fu, tu) = (types.is_unsigned(from), types.is_unsigned(to));
        let (fs, ts) = (types.size_align(from).0, types.size_align(to).0);
        match (types.is_float(from), types.is_float(to)) {
            (true, true) if fs == ts => self.rounded(&tl, v),
            (true, true) => self.val(&format!("{} {fl} {v} to {tl}", if fs < ts { "fpext" } else { "fptrunc" })),
            (false, true) => self.val(&format!("{} {fl} {v} to {tl}", if fu { "uitofp" } else { "sitofp" })),
            (false, false) if ts == fs => v.to_string(),
            (false, false) if ts < fs => self.val(&format!("trunc {fl} {v} to {tl}")),
            (false, false) => self.val(&format!("{} {fl} {v} to {tl}", if fu { "zext" } else { "sext" })),
            (true, false) => {
                // The same machine conversions as gc on amd64, also out of range.
                let d = if fl == "float" { self.val(&format!("fpext float {v} to double")) } else { v.to_string() };
                let cvt = |g: &mut Emit, d: &str, bits: u64| {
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
