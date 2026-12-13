//! Lowering of a checked package to textual LLVM IR (design/03-codegen.md).
//!
//! M1 lowers the AST directly. Values of "big" types are represented by a
//! pointer to memory that is never modified afterwards; all other values are
//! SSA operands.

mod call;
mod expr;
mod rtype;
mod stmt;

use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use dyigo_types::*;
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Clone)]
enum VarLoc {
    /// An alloca holding the variable.
    Stack { ptr: String, volatile: bool },
    /// An alloca holding a pointer to the heap-allocated variable.
    Boxed(String),
}

#[derive(Clone)]
struct Target {
    label: Option<String>,
    brk: String,
    cont: Option<String>,
}

#[derive(Default)]
struct Func {
    allocas: String,
    body: String,
    tmp: u32,
    block: String,
    terminated: bool,
    vars: HashMap<ObjId, VarLoc>,
    /// Variables taken from enclosing functions, in closure object order.
    captures: Vec<ObjId>,
    is_closure: bool,
    targets: Vec<Target>,
    labels: HashMap<String, String>,
    fallthrough: Option<String>,
    results: Vec<Ty>,
    result_locs: Vec<VarLoc>,
    frame: Option<String>,
    token: Option<String>,
}

pub struct Gen {
    info: Info,
    out: String,
    f: Func,
    strings: HashMap<Vec<u8>, String>,
    next: u32,
    rtypes: HashMap<Ty, String>,
    rtype_queue: Vec<Ty>,
    itabs: HashMap<(Ty, Ty), String>,
    wrappers: HashMap<(Ty, String), String>,
    zero_size: u64,
}

const ATTRS: &str =
    "nounwind \"frame-pointer\"=\"all\" \"probe-stack\"=\"inline-asm\" \"disable-tail-calls\"=\"true\"";

const RUNTIME: &str = r#"
@rt_zerobase = external global i64
declare void @rt_start(ptr) noreturn
declare noalias nonnull ptr @rt_alloc(i64, i8 zeroext)
declare i8 @rt_eq(ptr, ptr, ptr)
declare i8 @rt_iface_eq(ptr, ptr, ptr, ptr)
declare ptr @rt_itab(ptr, ptr)
declare void @rt_panic_assert(ptr, ptr, ptr) cold noreturn
declare void @rt_go(ptr)
declare void @rt_frame_push(ptr)
declare i32 @rt_checkpoint(ptr) returns_twice
declare void @rt_defer(ptr, ptr, i8 zeroext)
declare void @rt_defer_return(ptr)
declare void @rt_defer_callee(ptr)
declare void @rt_defer_forward(ptr, ptr)
declare ptr @rt_recover_token(ptr)
declare {ptr, ptr} @rt_recover(ptr)
declare void @rt_panic(ptr, ptr) cold noreturn
declare void @rt_panic_nil() cold noreturn
declare void @rt_panic_divide() cold noreturn
declare void @rt_panic_shift() cold noreturn
declare void @rt_panic_index(i64, i64, i8 zeroext) cold noreturn
declare void @rt_panic_slice(i64, i64, i32) cold noreturn
declare void @rt_panic_to_array(i64, i64) cold noreturn
declare void @rt_print_int(i64)
declare void @rt_print_uint(i64)
declare void @rt_print_float(double)
declare void @rt_print_float32(float)
declare void @rt_print_bool(i8 zeroext)
declare void @rt_print_string(ptr, i64)
declare void @rt_print_ptr(ptr)
declare void @rt_print_iface(ptr, ptr)
declare void @rt_print_slice(ptr, i64, i64)
declare {ptr, i64} @rt_concat(ptr, i64, ptr, i64)
declare i32 @rt_strcmp(ptr, i64, ptr, i64)
declare i8 @rt_streq(ptr, ptr, i64)
declare i64 @rt_decode_rune(ptr, i64, i64)
declare {ptr, i64} @rt_rune_to_string(i64)
declare {ptr, i64} @rt_bytes_to_string(ptr, i64)
declare {ptr, i64} @rt_runes_to_string(ptr, i64)
declare void @rt_string_to_bytes(ptr, ptr, i64)
declare void @rt_string_to_runes(ptr, ptr, i64)
declare void @rt_makeslice(ptr, ptr, i64, i64)
declare void @rt_growslice(ptr, ptr, i64)
declare i64 @rt_copy(ptr, i64, ptr, i64, i64)
declare ptr @rt_makemap(ptr, i64)
declare ptr @rt_mapget(ptr, ptr, ptr)
declare ptr @rt_mapassign(ptr, ptr, ptr)
declare void @rt_mapdelete(ptr, ptr, ptr)
declare void @rt_mapclear(ptr)
declare void @rt_mapiter(ptr, ptr)
declare i8 @rt_mapnext(ptr)
declare ptr @rt_makechan(ptr, i64)
declare i64 @rt_select(ptr, i64, i8 zeroext, ptr)
declare void @rt_send(ptr, ptr)
declare i8 @rt_recv(ptr, ptr)
declare void @rt_close(ptr)
declare i64 @rt_chanlen(ptr)
declare i64 @rt_chancap(ptr)
declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1 immarg)
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1 immarg)
declare i64 @llvm.x86.sse2.cvttsd2si64(<2 x double>)
declare i32 @llvm.x86.sse2.cvttsd2si(<2 x double>)
declare float @llvm.maximum.f32(float, float)
declare float @llvm.minimum.f32(float, float)
declare double @llvm.maximum.f64(double, double)
declare double @llvm.minimum.f64(double, double)
"#;

/// Generates the module of a main package, including the C `main`.
pub fn generate(info: Info) -> String {
    let mut g = Gen {
        info,
        out: String::new(),
        f: Func::default(),
        strings: HashMap::new(),
        next: 0,
        rtypes: HashMap::new(),
        rtype_queue: vec![],
        itabs: HashMap::new(),
        wrappers: HashMap::new(),
        zero_size: 8,
    };
    g.program();
    format!(
        "target triple = \"x86_64-unknown-linux-gnu\"\n{RUNTIME}\n@zero = private constant [{} x i8] zeroinitializer, align 16\n{}",
        g.zero_size, g.out
    )
}

impl Gen {
    fn program(&mut self) {
        let mut roots = vec![];
        for o in self.info.globals.clone() {
            let obj = self.info.objs[o as usize].clone();
            let ll = self.llty(obj.ty);
            let name = global_name(&obj);
            let (size, align) = self.info.types.size_align(obj.ty);
            writeln!(self.out, "{name} = internal global {ll} zeroinitializer, align {}", align.max(1)).unwrap();
            if self.info.types.has_pointers(obj.ty) {
                roots.push(format!("{{ptr, i64}} {{ptr {name}, i64 {size}}}"));
            }
        }
        for i in 0..self.info.funcs.len() {
            self.func_decl(i);
        }
        // Package variables, then init functions, then main.
        let init = std::mem::take(&mut self.info.init);
        self.begin(vec![]);
        for s in &init {
            let vals: Vec<_> =
                if s.lhs.len() == 1 { vec![self.expr_tv(&s.rhs)] } else { self.multi(&s.rhs, s.lhs.len()) };
            for (o, (v, t)) in s.lhs.iter().zip(vals) {
                if let Some(o) = o {
                    let obj = self.info.objs[*o as usize].clone();
                    let v = self.convert(&v, t, obj.ty);
                    self.store(obj.ty, &v, &global_name(&obj));
                }
            }
        }
        for i in self.info.inits.clone() {
            let s = self.info.funcs[i as usize].symbol.clone();
            self.emit(&format!("call void @{s:?}(ptr nest null)"));
        }
        self.emit("call void @\"main.main\"(ptr nest null)");
        self.term("ret void");
        let body = self.end();
        writeln!(self.out, "define internal void @go.start() {ATTRS} {{\n{body}}}").unwrap();

        let Kind::Interface(m) = self.info.types.ukind(ERROR).clone() else { unreachable!() };
        let error_sig = self.rtype(m[0].1);
        let string = self.rtype(Basic::String.ty());
        self.flush_rtypes();
        let n = roots.len();
        writeln!(self.out, "@go.roots = internal constant [{n} x {{ptr, i64}}] [{}]", roots.join(", ")).unwrap();
        writeln!(
            self.out,
            "@go.program = internal constant {{ptr, ptr, i64, ptr, ptr}} {{ptr @go.start, ptr @go.roots, i64 {n}, ptr {error_sig}, ptr {string}}}\n\
             define i32 @main() {{\n  call void @rt_start(ptr @go.program)\n  unreachable\n}}"
        )
        .unwrap();
    }

    // ---- function scaffolding

    fn begin(&mut self, results: Vec<Ty>) {
        self.f = Func { block: "entry".into(), results, ..Func::default() };
    }
    /// Finishes the current function and returns its text.
    fn end(&mut self) -> String {
        if !self.f.terminated {
            self.term("unreachable");
        }
        let f = std::mem::take(&mut self.f);
        format!("allocas:\n{}  br label %entry\nentry:\n{}", f.allocas, f.body)
    }

    /// Emits the prologue shared by declarations and literals, the body, and the epilogue.
    fn func_common(&mut self, params: &[(Option<ObjId>, Ty)], ft: &FuncType, body: &Block, pos: Pos, symbol: &str) {
        for (i, (o, t)) in params.iter().enumerate() {
            if let Some(o) = o {
                self.declare(*o, &format!("%p{i}"), *t);
            }
        }
        let has_defer = self.info.defers.contains(&pos);
        let results = self.f.results.clone();
        let mut locs = vec![];
        for (i, t) in results.iter().enumerate() {
            let named = ft.results[i].name.as_ref().map(|n| self.info.defs[&n.pos]);
            let zero = self.zero(*t);
            let loc = match named {
                Some(o) if self.escapes(o) => {
                    self.declare(o, &zero, *t);
                    self.f.vars[&o].clone()
                }
                _ if named.is_some() || has_defer => {
                    // Volatile because recovery reads the slot along an edge that
                    // LLVM does not know (design/03-codegen.md).
                    let loc = VarLoc::Stack { ptr: self.alloca(*t), volatile: has_defer };
                    self.store_loc(&loc, *t, &zero);
                    if let Some(o) = named {
                        self.f.vars.insert(o, loc.clone());
                    }
                    loc
                }
                _ => continue,
            };
            locs.push(loc);
        }
        self.f.result_locs = locs;
        if self.info.recovers.contains(&pos) {
            let t = self.val(&format!("call ptr @rt_recover_token(ptr {symbol})"));
            self.f.token = Some(t);
        }
        if has_defer {
            let frame = self.alloca_ll("[10 x i64]", 16);
            self.emit(&format!("call void @rt_frame_push(ptr {frame})"));
            let r = self.val(&format!("call i32 @rt_checkpoint(ptr {frame}) returns_twice"));
            let c = self.val(&format!("icmp ne i32 {r}, 0"));
            self.term(&format!("br i1 {c}, label %deferreturn, label %start"));
            self.label("start");
            self.f.frame = Some(frame);
        }
        self.stmts(&body.stmts);
        if !self.f.terminated {
            if has_defer {
                self.br("deferreturn");
            } else if results.is_empty() {
                self.term("ret void");
            } else {
                self.term("unreachable");
            }
        }
        if let Some(frame) = self.f.frame.clone() {
            self.label("deferreturn");
            self.emit(&format!("call void @rt_defer_return(ptr {frame})"));
            self.ret_slots();
        }
    }

    /// Returns the current contents of the result slots.
    fn ret_slots(&mut self) {
        let locs = self.f.result_locs.clone();
        let results = self.f.results.clone();
        let vals: Vec<_> = locs.iter().zip(&results).map(|(l, t)| self.load_loc(l, *t)).collect();
        self.ret(&vals);
    }
    fn ret(&mut self, vals: &[String]) {
        let tys = self.f.results.clone();
        match vals.len() {
            0 => self.term("ret void"),
            1 => {
                let v = self.to_first_class(tys[0], &vals[0]);
                let t = self.llty(tys[0]);
                self.term(&format!("ret {t} {v}"));
            }
            _ => {
                let agg = self.llty_results(&tys);
                let mut acc = "poison".to_string();
                for (i, (v, t)) in vals.iter().zip(&tys).enumerate() {
                    let v = self.to_first_class(*t, v);
                    let t = self.llty(*t);
                    acc = self.val(&format!("insertvalue {agg} {acc}, {t} {v}, {i}"));
                }
                self.term(&format!("ret {agg} {acc}"));
            }
        }
    }

    fn func_decl(&mut self, i: usize) {
        let fi = self.info.funcs[i].clone();
        let d = &fi.decl;
        let Kind::Func(sig) = self.info.types.kind(fi.sig).clone() else { unreachable!() };
        let obj = |g: &Gen, p: &Param| p.name.as_ref().map(|n| g.info.defs[&n.pos]);
        let mut params = vec![];
        if let Some(r) = &d.recv {
            params.push((obj(self, r), fi.recv.unwrap()));
        }
        for (p, t) in d.sig.params.iter().zip(&sig.params) {
            params.push((obj(self, p), *t));
        }
        self.begin(sig.results.clone());
        let symbol = format!("@{:?}", fi.symbol);
        self.func_common(&params, &d.sig, d.body.as_ref().unwrap(), d.pos, &symbol);
        let body = self.end();
        let tys: Vec<_> = params.iter().map(|p| p.1).collect();
        let head = self.header(&symbol, &tys, &sig.results);
        writeln!(self.out, "{head} {{\n{body}}}").unwrap();
    }

    fn header(&mut self, symbol: &str, params: &[Ty], results: &[Ty]) -> String {
        let p: Vec<_> = params.iter().enumerate().map(|(i, t)| format!(", {} %p{i}", self.llparam(*t))).collect();
        format!("define internal {} {symbol}(ptr nest %ctx{}) {ATTRS}", self.llty_results(results), p.concat())
    }

    /// Compiles a synthetic function with the given parameters.
    fn synth(&mut self, symbol: &str, params: &[Ty], results: &[Ty], f: impl FnOnce(&mut Gen)) {
        let saved = std::mem::take(&mut self.f);
        self.begin(results.to_vec());
        f(self);
        if !self.f.terminated {
            self.term("ret void");
        }
        let body = self.end();
        self.f = saved;
        let head = self.header(symbol, params, results);
        writeln!(self.out, "{head} {{\n{body}}}").unwrap();
    }

    fn func_lit(&mut self, e: &Expr, sig: &FuncType, body: &Block) -> String {
        let t = self.info.tv[&e.id].ty;
        let Kind::Func(st) = self.info.types.ukind(t).clone() else { unreachable!() };
        let symbol = self.fresh("func");
        let saved = std::mem::take(&mut self.f);
        self.begin(st.results.clone());
        self.f.is_closure = true;
        let params: Vec<_> = sig
            .params
            .iter()
            .zip(&st.params)
            .map(|(p, t)| (p.name.as_ref().map(|n| self.info.defs[&n.pos]), *t))
            .collect();
        self.func_common(&params, sig, body, e.pos, &symbol);
        let captures = std::mem::take(&mut self.f.captures);
        let text = self.end();
        self.f = saved;
        let head = self.header(&symbol, &st.params, &st.results);
        writeln!(self.out, "{head} {{\n{text}}}").unwrap();
        let boxes: Vec<_> = captures.iter().map(|o| self.box_ptr(*o)).collect();
        self.closure(&symbol, &boxes)
    }

    /// Builds a closure object holding `code` and pointer-sized `words`.
    fn closure(&mut self, code: &str, words: &[String]) -> String {
        if words.is_empty() {
            let name = format!("@{:?}", format!("{}$f", code.trim_matches(|c| c == '@' || c == '"')));
            if self.strings.insert(name.clone().into_bytes(), String::new()).is_none() {
                writeln!(self.out, "{name} = internal constant ptr {code}").unwrap();
            }
            return name;
        }
        let p = self.val(&format!("call ptr @rt_alloc(i64 {}, i8 zeroext 0)", 8 + 8 * words.len()));
        self.emit(&format!("store ptr {code}, ptr {p}"));
        for (i, w) in words.iter().enumerate() {
            let a = self.offset(&p, 8 + 8 * i as u64);
            self.emit(&format!("store ptr {w}, ptr {a}"));
        }
        p
    }

    // ---- variables

    fn escapes(&self, o: ObjId) -> bool {
        matches!(self.info.objs[o as usize].kind, ObjKind::Var { escapes: true, .. })
    }
    /// Creates local variable `o` with an initial value.
    fn declare(&mut self, o: ObjId, v: &str, t: Ty) {
        let loc = if self.escapes(o) || self.info.types.size_align(t).0 > 1 << 20 {
            let p = self.new_object(t);
            self.store(t, v, &p);
            // A redeclaration in a loop reuses the slot but not the object.
            let slot = match self.f.vars.get(&o) {
                Some(VarLoc::Boxed(s)) => s.clone(),
                _ => self.alloca_ll("ptr", 8),
            };
            self.emit(&format!("store ptr {p}, ptr {slot}"));
            VarLoc::Boxed(slot)
        } else {
            let ptr = match self.f.vars.get(&o) {
                Some(VarLoc::Stack { ptr, .. }) => ptr.clone(),
                _ => self.alloca(t),
            };
            self.store(t, v, &ptr);
            VarLoc::Stack { ptr, volatile: false }
        };
        self.f.vars.insert(o, loc);
    }

    /// The heap address of a captured variable.
    fn box_ptr(&mut self, o: ObjId) -> String {
        match self.var_loc(o) {
            VarLoc::Boxed(s) => self.val(&format!("load ptr, ptr {s}")),
            VarLoc::Stack { .. } => unreachable!("captured variable {} is not boxed", self.info.objs[o as usize].name),
        }
    }

    fn var_loc(&mut self, o: ObjId) -> VarLoc {
        if let Some(l) = self.f.vars.get(&o) {
            return l.clone();
        }
        assert!(self.f.is_closure, "variable {} used before its declaration", self.info.objs[o as usize].name);
        // First use of a captured variable: load its box in the entry block.
        let i = self.f.captures.len();
        self.f.captures.push(o);
        let slot = format!("%cap{i}");
        write!(
            self.f.allocas,
            "  {slot} = alloca ptr\n  {slot}.a = getelementptr i8, ptr %ctx, i64 {}\n  {slot}.b = load ptr, ptr {slot}.a\n  store ptr {slot}.b, ptr {slot}\n",
            8 + 8 * i
        )
        .unwrap();
        let l = VarLoc::Boxed(slot);
        self.f.vars.insert(o, l.clone());
        l
    }

    fn load_loc(&mut self, l: &VarLoc, t: Ty) -> String {
        match l {
            VarLoc::Boxed(s) => {
                let p = self.val(&format!("load ptr, ptr {s}"));
                self.load(t, &p)
            }
            VarLoc::Stack { ptr, volatile: true } if !self.big(t) => {
                let ll = self.llty(t);
                self.val(&format!("load volatile {ll}, ptr {ptr}"))
            }
            VarLoc::Stack { ptr, volatile: true } => {
                let a = self.alloca(t);
                let size = self.info.types.size_align(t).0;
                self.emit(&format!("call void @llvm.memmove.p0.p0.i64(ptr {a}, ptr {ptr}, i64 {size}, i1 true)"));
                a
            }
            VarLoc::Stack { ptr, .. } => self.load(t, ptr),
        }
    }
    fn store_loc(&mut self, l: &VarLoc, t: Ty, v: &str) {
        match l {
            VarLoc::Boxed(s) => {
                let p = self.val(&format!("load ptr, ptr {s}"));
                self.store(t, v, &p);
            }
            VarLoc::Stack { ptr, volatile: true } => {
                if self.big(t) {
                    let size = self.info.types.size_align(t).0;
                    self.emit(&format!("call void @llvm.memmove.p0.p0.i64(ptr {ptr}, ptr {v}, i64 {size}, i1 true)"));
                } else {
                    let ll = self.llty(t);
                    self.emit(&format!("store volatile {ll} {v}, ptr {ptr}"));
                }
            }
            VarLoc::Stack { ptr, .. } => self.store(t, v, ptr),
        }
    }

    // ---- emission helpers

    fn fresh(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("@{prefix}.{}", self.next)
    }
    fn emit(&mut self, s: &str) {
        if self.f.terminated {
            // Unreachable code still has to be well formed.
            let l = self.new_label("dead");
            self.label(&l);
        }
        self.f.body.push_str("  ");
        self.f.body.push_str(s);
        self.f.body.push('\n');
    }
    fn val(&mut self, s: &str) -> String {
        self.f.tmp += 1;
        let t = format!("%t{}", self.f.tmp);
        self.emit(&format!("{t} = {s}"));
        t
    }
    fn term(&mut self, s: &str) {
        self.emit(s);
        self.f.terminated = true;
    }
    fn new_label(&mut self, p: &str) -> String {
        self.f.tmp += 1;
        format!("{p}{}", self.f.tmp)
    }
    /// Starts block `l`, falling through from the current one.
    fn label(&mut self, l: &str) {
        if !self.f.terminated {
            self.f.body.push_str(&format!("  br label %{l}\n"));
        }
        self.f.terminated = false;
        self.f.body.push_str(&format!("{l}:\n"));
        self.f.block = l.to_string();
    }
    fn br(&mut self, l: &str) {
        self.term(&format!("br label %{l}"));
    }
    fn cond_br(&mut self, c: &str, a: &str, b: &str) {
        self.term(&format!("br i1 {c}, label %{a}, label %{b}"));
    }
    /// Calls the noreturn function `call` if `c` holds.
    fn check(&mut self, c: &str, call: &str) {
        let (bad, ok) = (self.new_label("bad"), self.new_label("ok"));
        self.cond_br(c, &bad, &ok);
        self.label(&bad);
        self.emit(&format!("call void {call}"));
        self.term("unreachable");
        self.label(&ok);
    }
    fn alloca_ll(&mut self, ll: &str, align: u64) -> String {
        self.f.tmp += 1;
        let t = format!("%a{}", self.f.tmp);
        writeln!(self.f.allocas, "  {t} = alloca {ll}, align {}", align.max(1)).unwrap();
        t
    }
    fn alloca(&mut self, t: Ty) -> String {
        let (ll, a) = (self.llty(t), self.info.types.size_align(t).1);
        self.alloca_ll(&ll, a)
    }
    fn offset(&mut self, p: &str, off: u64) -> String {
        if off == 0 { p.to_string() } else { self.val(&format!("getelementptr i8, ptr {p}, i64 {off}")) }
    }
    fn nil_check(&mut self, p: &str) {
        if p.starts_with('@') {
            return;
        }
        let p = if p == "zeroinitializer" { "null" } else { p };
        let c = self.val(&format!("icmp eq ptr {p}, null"));
        self.check(&c, "@rt_panic_nil()");
    }
    /// Allocates a zeroed object of type `t` on the heap.
    fn new_object(&mut self, t: Ty) -> String {
        let (size, noscan) = (self.info.types.size_align(t).0, !self.info.types.has_pointers(t));
        self.val(&format!("call ptr @rt_alloc(i64 {size}, i8 zeroext {})", noscan as u8))
    }

    // ---- types and memory

    /// Values of these types are passed around by address.
    fn big(&self, t: Ty) -> bool {
        matches!(self.info.types.ukind(t), Kind::Array(..) | Kind::Struct(_)) && self.info.types.size_align(t).0 > 128
    }
    fn llparam(&self, t: Ty) -> String {
        if self.big(t) { "ptr".into() } else { self.llty(t) }
    }
    fn llty(&self, t: Ty) -> String {
        let ty = &self.info.types;
        match ty.ukind(t) {
            Kind::Basic(b) => match b {
                Basic::Bool | Basic::UntypedBool => "i8".into(),
                Basic::Float32 => "float".into(),
                Basic::Float64 | Basic::UntypedFloat => "double".into(),
                Basic::String | Basic::UntypedString => "{ptr, i64}".into(),
                Basic::UnsafePointer | Basic::UntypedNil => "ptr".into(),
                Basic::UntypedRune => "i32".into(),
                _ => format!("i{}", b.int_info().map_or(64, |i| i.0)),
            },
            Kind::Slice(_) => "{ptr, i64, i64}".into(),
            Kind::Interface(_) => "{ptr, ptr}".into(),
            Kind::Array(n, e) => format!("[{n} x {}]", self.llty(*e)),
            Kind::Struct(f) => {
                let mut v: Vec<_> = f.iter().map(|f| self.llty(f.ty)).collect();
                let size = ty.size_align(t).0;
                if size > 0 && f.last().is_some_and(|f| ty.size_align(f.ty).0 == 0) {
                    v.push("i8".into());
                }
                format!("{{{}}}", v.join(", "))
            }
            Kind::Tuple(v) => self.llty_results(v),
            _ => "ptr".into(),
        }
    }
    fn llty_results(&self, v: &[Ty]) -> String {
        match v {
            [] => "void".into(),
            [t] => self.llty(*t),
            _ => format!("{{{}}}", v.iter().map(|t| self.llty(*t)).collect::<Vec<_>>().join(", ")),
        }
    }
    fn zero(&mut self, t: Ty) -> String {
        if self.big(t) {
            self.zero_size = self.zero_size.max(self.info.types.size_align(t).0);
            return "@zero".into();
        }
        "zeroinitializer".into()
    }
    fn load(&mut self, t: Ty, p: &str) -> String {
        if self.big(t) {
            let a = self.alloca(t);
            self.store(t, p, &a);
            return a;
        }
        let ll = self.llty(t);
        let align = self.info.types.size_align(t).1;
        self.val(&format!("load {ll}, ptr {p}, align {align}"))
    }
    /// Every pointer store of generated code goes through here or `store_loc`
    /// (write barriers, M6).
    fn store(&mut self, t: Ty, v: &str, p: &str) {
        let (size, align) = self.info.types.size_align(t);
        if size == 0 {
            return;
        }
        if self.big(t) {
            self.emit(&format!(
                "call void @llvm.memmove.p0.p0.i64(ptr align {align} {p}, ptr {v}, i64 {size}, i1 false)"
            ));
            return;
        }
        let ll = self.llty(t);
        self.emit(&format!("store {ll} {v}, ptr {p}, align {align}"));
    }
    fn to_first_class(&mut self, t: Ty, v: &str) -> String {
        if self.big(t) {
            let ll = self.llty(t);
            return self.val(&format!("load {ll}, ptr {v}"));
        }
        v.to_string()
    }
    /// Inverse of `to_first_class`.
    fn from_first_class(&mut self, t: Ty, v: &str) -> String {
        if self.big(t) {
            let a = self.alloca(t);
            let ll = self.llty(t);
            self.emit(&format!("store {ll} {v}, ptr {a}"));
            return a;
        }
        v.to_string()
    }
    /// Puts a value in memory and returns its address.
    fn spill(&mut self, t: Ty, v: &str) -> String {
        if self.big(t) {
            return v.to_string();
        }
        let a = self.alloca(t);
        self.store(t, v, &a);
        a
    }
    fn extract(&mut self, ll: &str, v: &str, i: usize) -> String {
        self.val(&format!("extractvalue {ll} {v}, {i}"))
    }
    /// The first two words: pointer and length of a string or slice, type word
    /// and data of an interface.
    fn parts(&mut self, t: Ty, v: &str) -> (String, String) {
        let ll = self.llty(t);
        (self.extract(&ll, v, 0), self.extract(&ll, v, 1))
    }
    fn aggregate(&mut self, ll: &str, parts: &[(&str, &str)]) -> String {
        let mut acc = "poison".to_string();
        for (i, (t, v)) in parts.iter().enumerate() {
            acc = self.val(&format!("insertvalue {ll} {acc}, {t} {v}, {i}"));
        }
        acc
    }

    /// A pointer to constant bytes.
    fn bytes(&mut self, b: &[u8]) -> String {
        if b.is_empty() {
            return "null".into();
        }
        if let Some(s) = self.strings.get(b) {
            if !s.is_empty() {
                return s.clone();
            }
        }
        let name = self.fresh("str");
        let mut text = String::new();
        for c in b {
            if (c.is_ascii_graphic() || *c == b' ') && !matches!(c, b'"' | b'\\') {
                text.push(*c as char);
            } else {
                write!(text, "\\{c:02X}").unwrap();
            }
        }
        writeln!(self.out, "{name} = private unnamed_addr constant [{} x i8] c\"{text}\"", b.len()).unwrap();
        self.strings.insert(b.to_vec(), name.clone());
        name
    }
}

fn global_name(o: &Obj) -> String {
    format!("@{:?}", format!("var.{}", o.name))
}
