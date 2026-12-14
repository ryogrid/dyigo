//! Generates textual LLVM IR from TIR (design/03-codegen.md).
//!
//! Values of "big" types are represented by a pointer to memory that is never
//! modified afterwards; all other values are SSA operands.

mod barrier;
mod calls;
mod data;
mod expr;
mod liveness;
mod rtype;
mod runtime;
mod stmt;
mod units;

pub use units::{intrinsic_names, Modules};

use dyigo_syntax::{Position, SourceMap};
use dyigo_tir::*;
use runtime::{ATTRS, GC};
use std::cell::RefCell;
use dyigo_syntax::hash::{HashMap, HashSet};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::rc::Rc;

#[derive(Clone)]
enum Loc {
    /// An alloca holding the variable. Volatile if recovery from a panic reads it.
    Stack { ptr: String, volatile: bool },
    /// An alloca holding a pointer to the variable, on the heap or in the frame of another function. Volatile, so that
    /// recovery finds it, if `FuncState::kept` has it.
    Boxed(String),
}

#[derive(Default)]
struct FuncState {
    id: FuncId,
    allocas: String,
    body: String,
    tmp: u32,
    block: String,
    terminated: bool,
    vars: HashMap<VarId, Loc>,
    /// Addresses in the frame of the function, besides those of allocas.
    in_frame: HashSet<String>,
    /// Those that nothing else points to: of variables and temporaries whose address is not taken.
    private: HashSet<String>,
    has_frame: bool,
    /// An internal function of package runtime.
    runtime: bool,
    /// Stores that are to follow one common test of the write barrier.
    pending: barrier::Stores,
    kept: HashSet<String>,
    /// Slices with an array in the frame for their first elements.
    appended: HashSet<VarId>,
    /// Variables to clear before calls that collect garbage; all are in memory then.
    dead: Option<HashMap<*const Stmt, Vec<VarId>>>,
    /// Temporaries with pointers, in such a function: those of earlier statements, then those of the
    /// current one.
    temps: Vec<(String, u64)>,
    old_temps: usize,
    /// The current position, and the one that `line` and `file` are for.
    at: u32,
    resolved: u32,
    line: (usize, usize),
    /// Positions of the instructions so far.
    locations: Vec<units::Location>,
    /// Files of all positions so far and the calls that they are inlined at, starting with the
    /// file of the function; and the current one.
    files: Vec<(String, usize)>,
    file: usize,
    /// Functions inlined so far. The current one, counted from 1.
    inlines: Vec<units::Inline>,
    inline: usize,
}

pub struct Emit {
    p: Program,
    map: Rc<RefCell<SourceMap>>,
    defs: BTreeMap<String, units::Def>,
    /// Symbols of data emitted so far.
    defined: HashSet<String>,
    unit_sizes: HashMap<String, usize>,
    intrinsics: HashMap<String, String>,
    /// Declarations of functions implemented outside of Go.
    externals: HashMap<String, String>,
    /// The current directory.
    cwd: String,
    f: FuncState,
    strings: HashMap<Vec<u8>, String>,
    next: u32,
    rtypes: HashMap<Ty, String>,
    rtype_queue: Vec<Ty>,
    type_ids: HashMap<Ty, String>,
    /// Number of types by hash.
    type_names: HashMap<u128, u32>,
    itabs: HashMap<(Ty, Ty), String>,
    static_itabs: Vec<String>,
    zero_size: u64,
    ntypelinks: usize,
    /// Result types of all functions.
    results: Vec<Vec<Ty>>,
}

/// An LLVM module.
pub struct Module {
    pub name: String,
    pub ir: String,
}

/// Generates the modules of a whole program, including the C `main`.
pub fn emit(p: Program, map: Rc<RefCell<SourceMap>>) -> Modules {
    let mut g = Emit {
        p, map, defs: BTreeMap::new(), defined: HashSet::default(), unit_sizes: HashMap::default(), intrinsics: units::intrinsics(),
        externals: HashMap::default(), cwd: std::env::current_dir().unwrap_or_default().display().to_string(), f: FuncState::default(), strings: HashMap::default(), next: 0, rtypes: HashMap::default(),
        rtype_queue: vec![], type_ids: HashMap::default(), type_names: HashMap::default(), itabs: HashMap::default(), static_itabs: vec![], zero_size: 8, ntypelinks: 0, results: vec![],
    };
    g.program();
    g.modules()
}

impl Emit {
    fn program(&mut self) {
        let globals = std::mem::take(&mut self.p.globals);
        let mut roots = vec![];
        for g in &globals {
            let (size, align) = self.p.types.size_align(g.ty);
            let name = global_name(g);
            if g.foreign {
                // C code may call it as well, with a type that does not matter here.
                self.externals.entry(g.symbol.clone()).or_insert_with(|| format!("{name} = external global i8\n"));
                continue;
            }
            // runtime.zeroVal, an array of bytes, is used as a value of any type.
            let align = if size >= 8 { align.max(8) } else { align.max(1) };
            let (on, mut init) = (Data::Int(1.into()), &g.init);
            // As the linker of the oracle does: without a reader, there is no memory profile.
            if g.symbol == "runtime.disableMemoryProfiling" && !self.p.funcs.iter().any(|f| f.symbol == "runtime.memProfileInternal" && !f.unused) {
                init = &on;
            }
            let (ll, init) = self.global_init(&globals, g.ty, init);
            // reflect relies on faults of writes to this.
            let kind = if g.symbol == "runtime.staticuint64s" { "constant " } else { "global " };
            self.define(&name, kind, &format!("{ll} {init}, align {align}"));
            if self.p.types.has_pointers(g.ty) && size > 0 {
                roots.push(self.root(&name, g.ty));
            }
        }
        self.p.globals = globals;
        let funcs = std::mem::take(&mut self.p.funcs);
        self.results = funcs.iter().map(|f| f.results.iter().map(|v| self.p.vars[*v as usize].ty).collect()).collect();
        // Symbols and captures are needed while bodies are emitted.
        self.p.funcs = funcs
            .iter()
            .map(|f| Func {
                symbol: f.symbol.clone(), name: f.name.clone(), captures: f.captures.clone(), params: f.params.clone(), token: f.token, pos: f.pos,
                wrapper: f.wrapper, ..Func::default()
            })
            .collect();
        // Each is freed when it is done.
        for (i, f) in funcs.into_iter().enumerate().filter(|f| !f.1.unused) {
            self.func(i as FuncId, &f);
        }
        self.flush_rtypes();
        self.reflect_calls();
        let itabs: Vec<_> = self.static_itabs.iter().map(|s| format!("ptr {s}")).collect();
        let n = roots.len();
        self.define("@go.roots", "constant ", &format!("[{n} x {{ptr, i64, i64, ptr}}] [{}]", roots.join(", ")));
        self.define("@go.itabs", "constant ", &format!("[{} x ptr] [{}]", itabs.len(), itabs.join(", ")));
        let hooks: Vec<_> = self.p.hooks.clone().into_iter().map(|f| format!("ptr {}", self.symbol(f))).collect();
        let start = self.static_closure(self.p.start);
        let h = hooks.len();
        self.define(
            "@go.program",
            "constant ",
            &format!(
                "{{ptr, ptr, i64, ptr, i64, ptr, i64, [{h} x ptr]}} {{ptr {start}, ptr @go.roots, i64 {n}, ptr @go.itabs, i64 {}, \
                 ptr @go.typelinks, i64 {}, [{h} x ptr] [{}]}}",
                itabs.len(), self.ntypelinks, hooks.join(", ")
            ),
        );
        let z = self.zero_size;
        self.define("@go.zero", "constant ", &format!("[{z} x i8] zeroinitializer, align 16"));
        self.defs.insert("rt_type_equal".into(), units::Def::plain("data", runtime::TYPE_EQUAL.0, runtime::TYPE_EQUAL.1));
        self.defs.insert("rt_type_hash".into(), units::Def::plain("data", runtime::TYPE_HASH.0, runtime::TYPE_HASH.1));
        let main = "define i32 @main(i32 %argc, ptr %argv) {\n  call void @rt_start(ptr @go.program, i32 %argc, ptr %argv)\n  unreachable\n}\n";
        self.defs.insert("main".into(), units::Def::plain("data", main, "declare i32 @main(i32, ptr)\n"));
    }

    /// struct Root of crates/rt for a variable: address, size and number of elements, pointers of each.
    fn root(&mut self, name: &str, mut t: Ty) -> String {
        let mut n = 1;
        while let Kind::Array(k, e) = *self.p.types.ukind(t) {
            (n, t) = (n * k, e);
        }
        let mut words = vec![];
        self.pointer_words(t, 0, &mut words);
        let size = self.p.types.size_align(t).0;
        let mut bits = vec![0u8; (size as usize / 8).div_ceil(8)];
        words.iter().for_each(|w| bits[*w as usize / 8] |= 1 << (w % 8));
        let mask = self.bytes(&bits);
        format!("{{ptr, i64, i64, ptr}} {{ptr {name}, i64 {size}, i64 {n}, ptr {mask}}}")
    }

    fn symbol(&self, f: FuncId) -> String {
        quoted(&self.p.funcs[f as usize].symbol)
    }

    // ---- functions

    fn func(&mut self, id: FuncId, f: &Func) {
        let symbol = self.symbol(id);
        let at = if f.pos == 0 { Position { file: "<autogenerated>".into(), line: 1, col: 1 } } else { self.map.borrow().position(f.pos) };
        self.f = FuncState { id, block: "entry".into(), has_frame: f.frame.is_some(), runtime: f.package == "runtime" && !exported(&f.symbol), at: f.pos, resolved: f.pos, line: (at.line, at.col), files: vec![(at.file.clone(), 0)], ..FuncState::default() };
        let tys = |v: &[VarId]| -> Vec<Ty> { v.iter().map(|v| self.p.vars[*v as usize].ty).collect() };
        let (params, results) = (tys(&f.params), tys(&f.results));
        let key = f.symbol.clone();
        let p: Vec<_> = params.iter().map(|t| format!(", {}", self.llparam(*t))).collect();
        let decl = format!("{} {symbol}(ptr nest{}) nounwind\n", self.llty_results(&results), p.concat());
        // Some functions with a Go body are better done by an instruction.
        if f.external || self.intrinsics.contains_key(&key) {
            self.externals.insert(key, format!("declare {decl}"));
            return;
        }

        self.f.dead = liveness::dead_variables(&self.p, f, &self.p.collecting);
        self.load_captures(&f.captures);
        if f.c_frame {
            self.c_frame(&f.params, &f.results);
        }
        for (i, v) in f.params.iter().enumerate() {
            self.declare(*v, &format!("%p{i}"));
        }
        for v in &f.results {
            let x = &self.p.vars[*v as usize];
            if f.frame.is_some() && !x.heap {
                // Recovery reads results along an edge LLVM does not know.
                let (ll, a) = (self.llty(x.ty), self.p.types.size_align(x.ty).1);
                let ptr = self.alloca_ll(&ll, a);
                self.f.vars.insert(*v, Loc::Stack { ptr, volatile: true });
            } else if f.frame.is_some() {
                let Loc::Boxed(slot) = self.loc(*v) else { unreachable!() };
                self.f.kept.insert(slot);
            }
            let zero = self.zero(self.p.vars[*v as usize].ty);
            self.declare(*v, &zero);
        }
        if let Some(t) = f.token {
            let x = self.val(&format!("call ptr @rt_recover_token(ptr {symbol})"));
            self.declare(t, &x);
        }
        if let Some(m) = f.wrapper_of {
            if self.p.funcs[m as usize].token.is_some() {
                let m = self.symbol(m);
                self.emit(&format!("call void @rt_defer_forward(ptr {symbol}, ptr {m})"));
            }
        }
        if let Some(v) = f.frame {
            let frame = self.alloca_ll("[10 x i64]", 16);
            self.declare(v, &frame);
            self.emit(&format!("call void @rt_frame_push(ptr {frame})"));
            let r = self.val(&format!("call i32 @rt_checkpoint(ptr {frame}) returns_twice"));
            let c = self.val(&format!("icmp ne i32 {r}, 0"));
            self.cond_br(&c, "deferreturn", "start");
            self.label("start");
            self.stmts(&f.body);
            self.label("deferreturn");
            self.set_pos(f.end);
            self.emit(&format!("call void @rt_defer_return(ptr {frame})"));
            self.ret(&f.results, &results);
        } else {
            self.stmts(&f.body);
            self.label("return");
            self.ret(&f.results, &results);
        }
        let s = std::mem::take(&mut self.f);
        let p: Vec<_> = params.iter().enumerate().map(|(i, t)| format!(", {} %p{i}", self.llparam(*t))).collect();
        // The optimiser takes more than linear time on huge functions, which are
        // initialisers of tables in practice. About half of the text are positions.
        let huge = s.body.len() > 2 << 20;
        // The frame of a function that enters a system call is looked at during that.
        let noinline = f.noinline || s.body.contains("@\"runtime.entersyscall");
        let attrs = if huge { " optnone noinline" } else if noinline { " noinline" } else { "" };
        let attributes = if f.nosplit { ATTRS.replace(" \"split-stack\"", "") } else { ATTRS.to_string() };
        // As in the oracle, loops of the runtime are not preempted: it relies on that (isAsyncSafePoint).
        let runtime = f.package == "runtime" || f.package.starts_with("internal/runtime/");
        let gc = if f.nosplit || runtime { "" } else { GC };
        // A section of its own lets the linker drop unused functions.
        let text = format!(
            "define hidden {} {symbol}(ptr nest %ctx{}) {attributes}{attrs} section \".text.go.{:x}\" {gc} !dbg {} {{\nallocas:\n{}  br label %entry\nentry:\n{}}}\n",
            self.llty_results(&results), p.concat(), hash128(key.as_bytes()), units::SUBPROGRAM, s.allocas, s.body
        );
        let (name, linkage_name) = debug_names(f);
        let files = s.files.into_iter().map(|(f, i)| (self.absolute(f), i)).collect();
        let scope = units::Scope { name, linkage_name, files, line: at.line, artificial: f.wrapper, inlines: s.inlines, locations: s.locations };
        self.define_func(&symbol, &f.package, text, format!("declare hidden {decl}"), scope);
    }

    /// Emits the body of a function inlined at the current position.
    fn inlined(&mut self, id: FuncId, body: &[Stmt]) {
        let f = &self.p.funcs[id as usize];
        let (at, pos) = (self.map.borrow().position(f.pos), f.pos);
        let (name, linkage_name) = debug_names(f);
        let artificial = f.wrapper;
        let file = self.absolute(at.file);
        self.resolve_pos();
        let outer = (self.f.inline, self.f.at, self.f.resolved, self.f.line, self.f.file);
        self.f.inlines.push(units::Inline { name, linkage_name, file, line: at.line, artificial, at: self.f.line, scope: self.f.file, outer: self.f.inline });
        self.f.inline = self.f.inlines.len();
        (self.f.at, self.f.resolved) = (pos, 0);
        self.stmts(body);
        (self.f.inline, self.f.at, self.f.resolved, self.f.line, self.f.file) = outer;
    }

    /// Relative names are those of arguments of the compiler, and gc makes them absolute.
    fn absolute(&self, file: String) -> String {
        match file.chars().next() {
            None => "??".into(),
            Some('<') => file,
            Some('/') => dyigo_syntax::line::clean(&file),
            _ => dyigo_syntax::line::clean(&format!("{}/{file}", self.cwd)),
        }
    }

    /// Places the parameters and results as in the frame of an assembly function of gc:
    /// {parameters, padding to a multiple of 8, results}, zeroed.
    fn c_frame(&mut self, params: &[VarId], results: &[VarId]) {
        let (mut offs, mut off) = (vec![], 0u64);
        for (i, v) in params.iter().chain(results).enumerate() {
            let (size, align) = self.p.types.size_align(self.p.vars[*v as usize].ty);
            off = off.next_multiple_of(if i == params.len() { 8 } else { align.max(1) });
            offs.push((*v, off));
            off += size;
        }
        let size = off.next_multiple_of(8);
        let frame = self.alloca_ll(&format!("[{size} x i8]"), 16);
        self.emit(&format!("call void @llvm.memset.p0.i64(ptr {frame}, i8 0, i64 {size}, i1 false)"));
        for (v, off) in offs {
            let ptr = self.offset(&frame, off);
            self.f.vars.insert(v, Loc::Stack { ptr, volatile: false });
        }
    }

    /// Returns the current contents of the result variables.
    fn ret(&mut self, vars: &[VarId], tys: &[Ty]) {
        let vals: Vec<_> = vars.iter().zip(tys).map(|(v, t)| { let x = self.load_var(*v); self.to_first_class(*t, &x) }).collect();
        self.ret_values(&vals, tys);
    }
    /// Returns first-class values.
    fn ret_values(&mut self, vals: &[String], tys: &[Ty]) {
        match vals.len() {
            0 => self.term("ret void"),
            1 => {
                let t = self.llresult(tys[0]);
                self.term(&format!("ret {t} {}", vals[0]));
            }
            _ => {
                let agg = self.llty_results(tys);
                let mut acc = "poison".to_string();
                for (i, (v, t)) in vals.iter().zip(tys).enumerate() {
                    let t = self.llresult(*t);
                    acc = self.val(&format!("insertvalue {agg} {acc}, {t} {v}, {i}"));
                }
                self.term(&format!("ret {agg} {acc}"));
            }
        }
    }

    // ---- closures: {code, captured values or addresses...}

    fn closure_layout(&self, captures: &[VarId]) -> (Vec<u64>, u64) {
        let (mut off, mut offs) = (8u64, vec![]);
        for v in captures {
            let x = &self.p.vars[*v as usize];
            let (s, a) = if x.by_ref() { (8, 8) } else { self.p.types.size_align(x.ty) };
            off = off.next_multiple_of(a.max(1));
            offs.push(off);
            off += s;
        }
        (offs, off)
    }
    fn load_captures(&mut self, captures: &[VarId]) {
        let (offs, _) = self.closure_layout(captures);
        for (v, off) in captures.iter().zip(offs) {
            let a = self.offset("%ctx", off);
            let x = self.p.vars[*v as usize].clone();
            let loc = if x.by_ref() {
                let slot = self.alloca_ll("ptr", 8);
                let p = self.val(&format!("load ptr, ptr {a}"));
                self.emit(&format!("store ptr {p}, ptr {slot}"));
                Loc::Boxed(slot)
            } else {
                // The closure object is immutable.
                Loc::Stack { ptr: a, volatile: false }
            };
            self.f.vars.insert(*v, loc);
        }
    }
    fn make_closure(&mut self, f: FuncId, mem: Storage) -> String {
        let captures = self.p.funcs[f as usize].captures.clone();
        if captures.is_empty() {
            return self.static_closure(f);
        }
        let (offs, size) = self.closure_layout(&captures);
        let p = match mem {
            Storage::Stack => self.alloca_ll(&format!("[{size} x i8]"), 8),
            _ => {
                let mut words = vec![];
                for (v, off) in captures.iter().zip(&offs) {
                    let x = &self.p.vars[*v as usize];
                    if x.by_ref() {
                        words.push(off / 8);
                    } else if self.p.types.has_pointers(x.ty) {
                        self.pointer_words(x.ty, off / 8, &mut words);
                    }
                }
                let ptr_bytes = words.last().map_or(0, |w| (w + 1) * 8);
                let rt = self.gc_type(size.next_multiple_of(8), ptr_bytes, &words);
                self.allocate(size.next_multiple_of(8), &rt, ptr_bytes > 0)
            }
        };
        let code = self.symbol(f);
        self.emit(&format!("store ptr {code}, ptr {p}"));
        for (v, off) in captures.iter().zip(offs) {
            let a = self.offset(&p, off);
            let x = self.p.vars[*v as usize].clone();
            if x.by_ref() {
                let b = self.var_addr(*v).0;
                self.store_new(Basic::UnsafePointer.ty(), &b, &a);
            } else {
                let x1 = self.load_var(*v);
                self.store_new(x.ty, &x1, &a);
            }
        }
        p
    }
    /// The func value of a function without captures: a constant closure object.
    fn static_closure(&mut self, f: FuncId) -> String {
        let code = self.symbol(f);
        let name = quoted(&format!("{}$f", self.p.funcs[f as usize].symbol));
        if !self.defined.contains(&name) {
            self.define(&name, "constant ", &format!("ptr {code}"));
        }
        name
    }

    // ---- variables

    /// The location of a variable, created on first use.
    fn loc(&mut self, v: VarId) -> Loc {
        if let Some(l) = self.f.vars.get(&v) {
            return l.clone();
        }
        let x = self.p.vars[v as usize].clone();
        assert_eq!(x.owner, self.f.id, "variable {} of {} is not captured", x.name, self.symbol(x.owner));
        let in_memory = self.f.dead.is_some() && self.p.types.has_pointers(x.ty);
        let l = if x.heap || self.huge(x.ty) {
            let slot = self.alloca_ll("ptr", 8);
            if self.f.dead.is_some() {
                self.f.kept.insert(slot.clone());
            }
            Loc::Boxed(slot)
        } else {
            let (ll, a) = (self.llty(x.ty), self.p.types.size_align(x.ty).1);
            let ptr = self.alloca_ll(&ll, a);
            if !x.by_ref() {
                self.f.private.insert(ptr.clone());
            }
            Loc::Stack { ptr, volatile: in_memory }
        };
        self.f.vars.insert(v, l.clone());
        l
    }
    /// Too large for a stack frame.
    fn huge(&self, t: Ty) -> bool {
        self.p.types.size_align(t).0 > 1 << 20
    }
    /// Too large for a result in registers or where LLVM would put it: functions return the address
    /// of a copy on the heap. Code for larger first-class values takes very long to generate.
    fn by_address(&self, t: Ty) -> bool {
        self.big(t) && self.p.types.size_align(t).0 > 1024
    }
    /// Creates a new instance of variable `v`.
    fn declare(&mut self, v: VarId, val: &str) {
        let t = self.p.vars[v as usize].ty;
        match self.loc(v) {
            Loc::Boxed(slot) => {
                let p = self.new_object(t);
                self.store_new(t, val, &p);
                let volatile = if self.f.kept.contains(&slot) { "volatile " } else { "" };
                self.emit(&format!("store {volatile}ptr {p}, ptr {slot}"));
            }
            Loc::Stack { ptr, volatile } => self.store_volatile(t, val, &ptr, volatile),
        }
    }
    /// Before the call `s` of a function that collects garbage: forgets what is not needed any more,
    /// also in registers.
    fn clear_dead(&mut self, s: *const Stmt) {
        let Some(vars) = self.f.dead.as_ref().and_then(|d| d.get(&s)).cloned() else { return };
        for v in vars {
            let t = self.p.vars[v as usize].ty;
            match self.f.vars.get(&v).cloned() {
                Some(Loc::Boxed(slot)) => self.emit(&format!("store volatile ptr null, ptr {slot}")),
                Some(Loc::Stack { ptr, volatile: true }) => {
                    let zero = self.zero(t);
                    self.store_volatile(t, &zero, &ptr, true);
                }
                _ => {}
            }
        }
        for i in 0..self.f.old_temps {
            let (p, size) = self.f.temps[i].clone();
            self.emit(&format!("call void @llvm.memset.p0.i64(ptr align 8 {p}, i8 0, i64 {size}, i1 true)"));
        }
        // The frames of the callees have slots that are never set, in which earlier calls left pointers.
        self.emit("call preserve_allcc void @rt_clear_stack()");
        let regs = ["ebx", "r12d", "r13d", "r14d", "r15d"].map(|r| format!("xorl %{r}, %{r}")).join("; ");
        self.emit(&format!("call void asm sideeffect \"{regs}\", \"~{{rbx}},~{{r12}},~{{r13}},~{{r14}},~{{r15}},~{{dirflag}},~{{fpsr}},~{{flags}}\"()"));
    }
    /// Assigns the result of a statement to a temporary.
    fn set_dst(&mut self, v: Option<VarId>, val: &str) {
        let Some(v) = v else { return };
        let t = self.p.vars[v as usize].ty;
        match self.loc(v) {
            // Temporaries are only boxed for their size, and then not allocated yet.
            Loc::Boxed(_) if self.p.vars[v as usize].name == ".t" => self.declare(v, val),
            _ => {
                let (p, volatile) = self.var_addr(v);
                self.store_volatile(t, val, &p, volatile);
            }
        }
    }
    /// Memory to receive the temporary `v` from a channel. The barrier for writes to the stack of another
    /// goroutine (sendDirect in chan.go) looks at the old contents, which must not be a stale pointer.
    fn dst_addr(&mut self, v: VarId) -> String {
        let t = self.p.vars[v as usize].ty;
        if let Loc::Boxed(slot) = self.loc(v) {
            let p = self.new_object(t);
            self.emit(&format!("store ptr {p}, ptr {slot}"));
            return p;
        }
        let p = self.var_addr(v).0;
        if self.p.types.has_pointers(t) {
            let size = self.p.types.size_align(t).0;
            self.clear(&p, size);
        }
        p
    }
    fn var_addr(&mut self, v: VarId) -> (String, bool) {
        match self.loc(v) {
            Loc::Boxed(slot) => {
                let volatile = if self.f.kept.contains(&slot) { "volatile " } else { "" };
                (self.val(&format!("load {volatile}ptr, ptr {slot}")), false)
            }
            Loc::Stack { ptr, volatile } => (ptr, volatile),
        }
    }
    fn load_var(&mut self, v: VarId) -> String {
        let t = self.p.vars[v as usize].ty;
        let (p, volatile) = self.var_addr(v);
        if !volatile {
            return self.load(t, &p);
        }
        if self.big(t) {
            let a = self.alloca(t);
            let size = self.p.types.size_align(t).0;
            self.emit(&format!("call void @llvm.memmove.p0.p0.i64(ptr {a}, ptr {p}, i64 {size}, i1 true)"));
            return a;
        }
        let ll = self.llty(t);
        self.val(&format!("load volatile {ll}, ptr {p}"))
    }

    // ---- emission helpers

    /// Sets the position of the following instructions, unless `pos` is 0. Returns the old one.
    fn set_pos(&mut self, pos: u32) -> u32 {
        if pos == 0 { self.f.at } else { std::mem::replace(&mut self.f.at, pos) }
    }
    /// Finds line and file of the current position, when an instruction needs them.
    fn resolve_pos(&mut self) {
        if self.f.at == self.f.resolved {
            return;
        }
        self.f.resolved = self.f.at;
        let p = self.map.borrow().position(self.f.at);
        self.f.line = (p.line, p.col);
        let (file, inline) = &self.f.files[self.f.file];
        if p.file != *file || *inline != self.f.inline {
            // Because of line directives and inlining.
            let here = (p.file, self.f.inline);
            let i = self.f.files.iter().position(|f| *f == here);
            self.f.file = i.unwrap_or_else(|| {
                self.f.files.push(here);
                self.f.files.len() - 1
            });
        }
    }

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
        if !self.f.pending.is_empty() && !self.passes_stores(s) {
            self.flush_stores();
        }
        let line = self.line(s);
        self.f.body.push_str(&line);
    }
    /// The text of an instruction, with the current position.
    fn line(&mut self, s: &str) -> String {
        // Merged calls have no line.
        let call = (s.starts_with("call ") || s.contains(" = call ")) && !s.contains("@llvm.");
        self.resolve_pos();
        let here = units::Location { at: self.f.line, file: self.f.file, inline: self.f.inline };
        if self.f.locations.last() != Some(&here) {
            self.f.locations.push(here);
        }
        format!("  {s}{}, !dbg {}\n", if call { " nomerge" } else { "" }, units::location(self.f.locations.len() - 1))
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
    /// The current block, for a phi of the one that follows. Unreachable code gets one of its own.
    fn here(&mut self) -> String {
        if self.f.terminated {
            let l = self.new_label("dead");
            self.label(&l);
        }
        self.flush_stores();
        self.f.block.clone()
    }
    /// Starts block `l`, falling through from the current one.
    fn label(&mut self, l: &str) {
        self.flush_stores();
        if !self.f.terminated {
            writeln!(self.f.body, "  br label %{l}").unwrap();
        }
        self.f.terminated = false;
        writeln!(self.f.body, "{l}:").unwrap();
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
    /// Memory for a temporary value of type `t`.
    fn alloca(&mut self, t: Ty) -> String {
        if self.huge(t) {
            return self.new_object(t);
        }
        let (ll, (size, a)) = (self.llty(t), self.p.types.size_align(t));
        let p = self.alloca_ll(&ll, a);
        self.f.private.insert(p.clone());
        if self.f.dead.is_some() && self.p.types.has_pointers(t) {
            self.f.temps.push((p.clone(), size));
        }
        p
    }
    fn offset(&mut self, p: &str, off: u64) -> String {
        if off == 0 {
            return p.to_string();
        }
        let a = self.val(&format!("getelementptr i8, ptr {p}, i64 {off}"));
        self.derive(p, &a);
        a
    }
    fn nil_check(&mut self, p: &str) {
        // The runtime does not dereference nil, other than by mistake, which is a fault.
        if p.starts_with('@') || self.f.runtime {
            return;
        }
        let p = null(p);
        let c = self.val(&format!("icmp eq ptr {p}, null"));
        self.check(&c, "@rt_panic_nil(ptr nest null)");
    }
    /// A zeroed object of type `t`.
    fn object(&mut self, t: Ty, mem: Storage) -> String {
        let (size, align) = self.p.types.size_align(t);
        if mem != Storage::Stack || size == 0 {
            return self.new_object(t);
        }
        let ll = self.llty(t);
        let p = self.alloca_ll(&ll, align.max(8));
        self.clear(&p, size);
        p
    }
    fn clear(&mut self, p: &str, size: u64) {
        if size > 0 {
            self.emit(&format!("call void @llvm.memset.p0.i64(ptr align 8 {p}, i8 0, i64 {size}, i1 false)"));
        }
    }

    // ---- types and memory

    /// Values of these types are passed around by address.
    fn big(&self, t: Ty) -> bool {
        matches!(self.p.types.ukind(t), Kind::Array(..) | Kind::Struct(_)) && self.p.types.size_align(t).0 > 128
    }
    fn llparam(&self, t: Ty) -> String {
        if self.big(t) { "ptr".into() } else { self.llty(t) }
    }
    fn llty(&self, t: Ty) -> String {
        let ty = &self.p.types;
        match ty.ukind(t) {
            Kind::Basic(b) => match b {
                Basic::Bool => "i8".into(),
                Basic::Float32 => "float".into(),
                Basic::Float64 => "double".into(),
                Basic::Complex64 => "{float, float}".into(),
                Basic::Complex128 => "{double, double}".into(),
                Basic::String => "{ptr, i64}".into(),
                Basic::UnsafePointer => "ptr".into(),
                _ => format!("i{}", b.int_info().unwrap().0),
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
            Kind::Invalid => panic!("value of invalid type"),
            _ => "ptr".into(),
        }
    }
    /// The type of a result. Huge values are returned as pointers to heap objects
    /// that nothing modifies.
    fn llresult(&self, t: Ty) -> String {
        if self.by_address(t) { "ptr".into() } else { self.llty(t) }
    }
    fn llty_results(&self, v: &[Ty]) -> String {
        match v {
            [] => "void".into(),
            [t] => self.llresult(*t),
            _ => format!("{{{}}}", v.iter().map(|t| self.llresult(*t)).collect::<Vec<_>>().join(", ")),
        }
    }
    fn zero(&mut self, t: Ty) -> String {
        if self.big(t) {
            self.zero_size = self.zero_size.max(self.p.types.size_align(t).0);
            return "@go.zero".into();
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
        let align = self.p.types.size_align(t).1;
        self.val(&format!("load {ll}, ptr {p}, align {align}"))
    }
    fn to_first_class(&mut self, t: Ty, v: &str) -> String {
        if self.by_address(t) && !self.huge(t) {
            let p = self.new_object(t);
            self.store_new(t, v, &p);
            return p;
        }
        if self.big(t) && !self.huge(t) {
            let ll = self.llty(t);
            return self.val(&format!("load {ll}, ptr {v}"));
        }
        v.to_string()
    }
    /// Inverse of `to_first_class`.
    fn from_first_class(&mut self, t: Ty, v: &str) -> String {
        if self.big(t) && !self.by_address(t) {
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
    /// and data of an interface, parts of a complex number.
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
            return s.clone();
        }
        // Named by content, so that unchanged code gives unchanged modules.
        let hash = hash128(b);
        let name = format!("@str.{hash:032x}");
        self.define(&name, "constant ", &format!("[{} x i8] c\"{}\", align 1", b.len(), escape(b)));
        self.strings.insert(b.to_vec(), name.clone());
        name
    }
}

/// The text of an LLVM string constant. "@" is escaped for units::references.
fn escape(b: &[u8]) -> String {
    let mut text = String::new();
    for c in b {
        if (c.is_ascii_graphic() || *c == b' ') && !matches!(c, b'"' | b'\\' | b'@') {
            text.push(*c as char);
        } else {
            write!(text, "\\{c:02X}").unwrap();
        }
    }
    text
}

/// The name of a function and its linkage name in the debug information. Like a demangled name of
/// C++, the latter tells whether there are parameters.
fn debug_names(f: &Func) -> (String, String) {
    let name = escape(f.name.as_bytes());
    let linkage_name = if f.params.is_empty() { format!("{name}()") } else { format!("{name}(...)") };
    (name, linkage_name)
}

/// FNV-1a with 128 bits.
fn hash128(b: &[u8]) -> u128 {
    b.iter().fold(0x6c62272e07bb014262b821756295c58d, |h, b| (h ^ *b as u128).wrapping_mul(0x0000000001000000000000000000013b))
}

/// An LLVM global name. Anything but plain characters is escaped.
fn quoted(s: &str) -> String {
    format!("@\"{}\"", escape(s.as_bytes()))
}
fn global_name(g: &Global) -> String {
    if g.foreign { quoted(&g.symbol) } else { quoted(&format!("var.{}", g.symbol)) }
}
/// Is it a function or method of the interface of its package?
fn exported(symbol: &str) -> bool {
    symbol.rsplit('.').next().is_some_and(|n| n.starts_with(|c: char| c.is_uppercase()))
}
fn null(p: &str) -> &str {
    if p == "zeroinitializer" { "null" } else { p }
}
