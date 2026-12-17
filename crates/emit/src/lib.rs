//! Generates textual LLVM IR from TIR (design/03-codegen.md).
//!
//! Values of "big" types are represented by a pointer to memory that is never
//! modified afterwards; all other values are SSA operands.

mod barrier;
mod calls;
mod combine;
mod data;
mod defers;
mod readonly;
mod expr;
mod lifetime;
mod liveness;
mod nonnil;
mod rtype;
mod runtime;
mod stmt;
mod units;

pub use units::{intrinsic_names, Modules};

use dyigo_pgo::Profile;
use dyigo_syntax::{Position, SourceMap};
use dyigo_tir::*;
use runtime::{ATTRS, CC, GC};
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
    /// Its name as in `Func::name`, and the first line.
    name: String,
    start: usize,
    wrapper: bool,
    allocas: String,
    body: String,
    tmp: u32,
    block: String,
    terminated: bool,
    /// Whether there are loops other than those by goto.
    loops: bool,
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
    /// Symbols of the functions called, and "" for others that are not known; the size of the larger
    /// variables in the frame.
    calls: HashSet<String>,
    frame_size: u64,
    /// Temporary values of the current statement, if it has no others in it, and their sizes.
    scoped: Option<Vec<(u64, String)>>,
    /// Where large variables are in use.
    ranges: lifetime::Ranges,
    /// A checkpoint is taken.
    resumable: bool,
    /// The assignment of an append to its own slice, and once the append has stored the header, the same as done (design/o3/02).
    in_place: Option<*const Stmt>,
    stored: Option<*const Stmt>,
    /// A `make` and the `copy` that follows it, emitted as one call: the statements, the source, and how many were copied.
    fused: Option<(*const Stmt, *const Stmt, Expr, String)>,
    /// Calls of the runtime can have attributes for what they do to memory (design/o2/02-runtime-calls.md).
    attributed: bool,
    /// The records of deferred calls to be called directly at the end, with their thunks, see `defers.rs`.
    open: Option<Vec<(String, FuncId, bool)>>,
    /// Variables that never change and are not nil.
    not_nil: HashSet<VarId>,
    /// Not nil after a call of a function that dereferences them first (nonnil.rs), up to the end of the current list of statements
    /// or the next label.
    after_calls: HashSet<VarId>,
    /// The number of caches for itabs.
    sites: u32,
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
    /// The caches of assertions to interfaces, which point to tables on the heap (design/o3/04-assertion-caches.md).
    assert_sites: Vec<String>,
    zero_size: u64,
    ntypelinks: usize,
    /// Result types of all functions.
    results: Vec<Vec<Ty>>,
    /// Functions without any calls that tracebacks could show.
    no_calls: Vec<bool>,
    level: u8,
    profile: Option<Profile>,
    /// What `big` has found.
    bigs: RefCell<HashMap<Ty, bool>>,
    /// Calls and the size of the frame, see `drop_checks`.
    calls: HashMap<String, (HashSet<String>, u64)>,
    defers: defers::Defers,
    /// For each function and parameter: dereferenced before the function can return (nonnil.rs).
    checked: Vec<Vec<bool>>,
    /// For each function and parameter: the literal that every caller passes, and whether the function reads it at all.
    ipo: (Vec<Vec<Option<Expr>>>, Vec<Vec<bool>>),
    /// Are reflect's own tests in the program? Only they set `reflect.callGC`.
    reflect_tests: bool,
}

/// The attributes of calls that only panic. A panic runs deferred functions inside the call, which may read anything; what they
/// write is seen where execution resumes, at a checkpoint (`returns_twice`), never after the call (design/o2/02,
/// design/o5/01-function-attributes.md). So LLVM may infer that a function whose only writes are such calls reads memory.
/// At -O0 only `noreturn cold`: LLVM's FastISel drops calls that do not write memory and whose result is unused.
pub(crate) fn panics() -> &'static str {
    if OPTIMIZE.load(std::sync::atomic::Ordering::Relaxed) { " memory(read) noreturn cold" } else { " noreturn cold" }
}
static OPTIMIZE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Whether LLVM will optimise the modules (not -O0).
pub fn set_optimize(on: bool) {
    OPTIMIZE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Variables of more bytes are not split, see `keep_whole`.
const WHOLE: u64 = 256;

/// Read-only globals up to this size are copied into the modules that use them.
const MAX_COPY: u64 = 4096;

/// What a call of the runtime does to memory: it reads any; it writes nothing the program sees, or only through its pointer arguments.
#[derive(Clone, Copy)]
pub(crate) enum Effects {
    Read,
    Hidden,
    Args,
}

/// The default level, see crates/rt/src/level.rs.
const ZEN3: u8 = 35;

/// An LLVM module.
pub struct Module {
    pub name: String,
    pub ir: String,
}

/// Generates the modules of a whole program, including the C `main`.
/// `level` is that of x86-64, or `ZEN3`.
pub fn emit(p: Program, map: Rc<RefCell<SourceMap>>, level: u8, profile: Option<Profile>) -> Modules {
    let mut g = Emit {
        p, map, defs: BTreeMap::new(), defined: HashSet::default(), unit_sizes: HashMap::default(), intrinsics: units::intrinsics(level),
        externals: HashMap::default(), cwd: std::env::current_dir().unwrap_or_default().display().to_string(), f: FuncState::default(), strings: HashMap::default(), next: 0, rtypes: HashMap::default(),
        rtype_queue: vec![], type_ids: HashMap::default(), type_names: HashMap::default(), itabs: HashMap::default(), static_itabs: vec![], assert_sites: vec![], zero_size: 8, ntypelinks: 0, results: vec![], no_calls: vec![], level, profile, bigs: RefCell::default(), calls: HashMap::default(), defers: Default::default(),
        reflect_tests: false,
        checked: vec![],
        ipo: (vec![], vec![]),
    };
    g.reflect_tests = g.p.funcs.iter().any(|f| f.package == "reflect_test");
    g.program();
    let order = g.call_graph();
    g.modules(order)
}

impl Emit {
    fn program(&mut self) {
        let read_only = readonly::find(&self.p, &self.p.funcs);
        if std::env::var_os("DYIGO_TIMES").is_some() {
            let mut loads = 0;
            for f in &self.p.funcs {
                walk(&f.body, &mut |s| s.exprs(&mut |e| count_globals(e, &self.p.globals, &read_only, &mut loads)));
            }
            eprintln!("{} of {} globals are read-only; {loads} uses of them in code", read_only.len(), self.p.globals.len());
        }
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
            let constant = g.symbol == "runtime.staticuint64s" || read_only.contains(&g.symbol);
            let kind = if constant { "constant " } else { "global " };
            self.define(&name, kind, &format!("{ll} {init}, align {align}"));
            // Other modules see the value of small ones (design/o2/03-read-only-globals.md).
            if read_only.contains(&g.symbol) && size <= MAX_COPY {
                let k = units::key(&name);
                self.defs.get_mut(&k).unwrap().decl = format!("{name} = available_externally hidden constant {ll} {init}, align {align}\n");
            }
            // Static data cannot point into the heap.
            if self.p.types.has_pointers(g.ty) && size > 0 && !constant {
                roots.push(self.root(&name, g.ty));
            }
        }
        self.p.globals = globals;
        let funcs = std::mem::take(&mut self.p.funcs);
        self.defers = defers::analyse(&self.p, &funcs);
        self.checked = nonnil::checked_on_entry(&self.p, &funcs);
        // Constant and unused parameters (design/o5/05, o5/06).
        self.p.funcs = funcs;
        self.ipo = self.interprocedural();
        let funcs = std::mem::take(&mut self.p.funcs);
        self.no_calls = funcs.iter().map(|f| if f.external { self.intrinsics.contains_key(&f.symbol) } else { calls_nothing(&f.body) }).collect();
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
        self.drop_checks();
        let itabs: Vec<_> = self.static_itabs.iter().map(|s| format!("ptr {s}")).collect();
        if !self.assert_sites.is_empty() {
            let mask = self.bytes(&[1]);
            for s in std::mem::take(&mut self.assert_sites) {
                roots.push(format!("{{ptr, i64, i64, ptr}} {{ptr {s}, i64 24, i64 1, ptr {mask}}}"));
            }
            self.define("@itab.empty", "constant ", "{i64, ptr, ptr} zeroinitializer, align 8");
        }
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
                "{{ptr, ptr, i64, ptr, i64, ptr, i64, i64, [{h} x ptr]}} {{ptr {start}, ptr @go.roots, i64 {n}, ptr @go.itabs, i64 {}, \
                 ptr @go.typelinks, i64 {}, i64 {}, [{h} x ptr] [{}]}}",
                itabs.len(), self.ntypelinks, self.level, hooks.join(", ")
            ),
        );
        let z = self.zero_size;
        self.define("@go.zero", "constant ", &format!("[{z} x i8] zeroinitializer, align 16"));
        self.defs.insert("rt_type_equal".into(), units::Def::plain("data", runtime::TYPE_EQUAL.0, runtime::TYPE_EQUAL.1));
        self.defs.insert("rt_type_hash".into(), units::Def::plain("data", runtime::TYPE_HASH.0, runtime::TYPE_HASH.1));
        let main = "define i32 @main(i32 %argc, ptr %argv) {\n  call void @rt_start(ptr @go.program, i32 %argc, ptr %argv)\n  unreachable\n}\n";
        self.defs.insert("main".into(), units::Def::plain("data", main, "declare i32 @main(i32, ptr)\n"));
    }

    /// The calls in the profile, by symbols, for the linker, which puts such functions next to each other.
    fn call_graph(&self) -> Vec<(String, String, i64)> {
        let Some(p) = &self.profile else { return vec![] };
        let mut symbols: HashMap<&str, &str> = HashMap::default();
        for f in self.p.funcs.iter().filter(|f| self.defs.contains_key(&f.symbol)) {
            symbols.entry(&f.name).or_insert(&f.symbol);
        }
        let mut out = vec![];
        for (caller, lines) in &p.calls {
            for (callee, weight) in lines.values().flatten() {
                if let (Some(a), Some(b)) = (symbols.get(&**caller), symbols.get(&**callee)) {
                    out.push((a.to_string(), b.to_string(), *weight));
                }
            }
        }
        out.sort();
        out
    }

    /// Finds the functions that need no check of the stack: they call no others that do, and have
    /// small frames, for which there is room below the guard. They do not count as places where
    /// a goroutine can be preempted, so that loops which call only them get a poll.
    fn drop_checks(&mut self) {
        const ROOM: u64 = 16 << 10;
        let mut callers: HashMap<&str, Vec<&str>> = HashMap::default();
        // Of each function, the calls not yet known to be harmless, and the stack needed.
        let mut open: HashMap<&str, (usize, u64)> = HashMap::default();
        let mut work = vec![];
        for (f, (calls, size)) in &self.calls {
            // Functions of crates/rt and libc may run below the guard. Those that panic check for themselves.
            let harmless = |c: &&String| {
                (!self.defs.contains_key(*c) && !c.is_empty() && !c.starts_with("runtime.entersyscall")) || c.starts_with("rt_panic_") || *c == "runtime.gopanic"
            };
            let rest: Vec<_> = calls.iter().filter(|c| !harmless(c)).collect();
            if rest.is_empty() && *size <= ROOM {
                work.push((f.as_str(), *size));
            }
            open.insert(f, (rest.len(), *size));
            rest.iter().for_each(|c| callers.entry(c).or_default().push(f));
        }
        let mut found = vec![];
        while let Some((f, size)) = work.pop() {
            found.push(f);
            for g in callers.get(f).into_iter().flatten() {
                let x = open.get_mut(g).unwrap();
                x.0 -= 1;
                x.1 = x.1.max(self.calls[*g].1 + size);
                if x.0 == 0 && x.1 <= ROOM {
                    work.push((g, x.1));
                }
            }
        }
        for f in found {
            self.defs.get_mut(f).unwrap().drop_check();
        }
    }

    /// Attributes of all generated functions. What is scheduled for Zen 3 runs well on others of the level.
    fn attrs(&self) -> String {
        format!("{ATTRS}{}", if self.level == ZEN3 { " \"tune-cpu\"=\"znver3\"" } else { "" })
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
        self.f = FuncState {
            id, name: f.name.clone(), start: at.line, wrapper: f.wrapper, block: "entry".into(), has_frame: f.frame.is_some(),
            runtime: f.package == "runtime" && !exported(&f.symbol), at: f.pos, resolved: f.pos, line: (at.line, at.col), files: vec![(at.file.clone(), 0)],
            ..FuncState::default()
        };
        let tys = |v: &[VarId]| -> Vec<Ty> { v.iter().map(|v| self.p.vars[*v as usize].ty).collect() };
        let (params, results) = (tys(&f.params), tys(&f.results));
        let key = f.symbol.clone();
        // Go has no undefined values: parameters and results of functions with a Go body are noundef, except words packed from
        // structs, whose padding is undefined (design/llvm-hints/03).
        let defined = !f.external && !f.c_frame && f.abi0.is_none() && !self.intrinsics.contains_key(&key) && std::env::var_os("DYIGO_NO_NOUNDEF").is_none();
        let nu = |e: &Self, t: Ty| match (defined && e.packed(t).is_none(), e.deref_hint(t)) {
            (false, _) => String::new(),
            (true, Some(h)) => format!(" noundef {h}"),
            (true, None) => " noundef".into(),
        };
        let ret_nu = if defined && self.llty_results(&results) != "void" && results.iter().all(|t| self.packed(*t).is_none()) {
            match results[..] {
                [t] if !self.by_address(t) => self.deref_hint(t).map_or("noundef ".into(), |h| format!("noundef {h} ")),
                _ => "noundef ".to_string(),
            }
        } else {
            String::new()
        };
        let p: Vec<_> = params.iter().map(|t| format!(", {}{}", self.llparam(*t), nu(self, *t))).collect();
        // A nosplit function does not check the stack guard, so a call of it is no safe point: loops that call nothing else need
        // their poll, or a collection waits for them (forEachP) with the write barrier on.
        let leaf = if f.nosplit { " \"gc-leaf-function\"" } else { "" };
        let decl = format!("{CC} {ret_nu}{} {symbol}(ptr nest{}{}) nounwind{leaf}\n", self.llty_results(&results), self.out_params(&results, |_| String::new()), p.concat());
        if let Some(entry) = &f.abi0_entry {
            self.abi0_entry(entry, &symbol);
        }
        if let Some((target, size)) = &f.abi0 {
            self.abi0_thunk(&symbol, target, *size);
            return;
        }
        // Some functions with a Go body are better done by an instruction.
        if f.external || self.intrinsics.contains_key(&key) {
            self.externals.insert(key, format!("declare {decl}"));
            return;
        }

        // reflect.Value.call calls runtime.GC if `callGC`, which only reflect's tests set: kept in memory, its variables would
        // cost a third of the time of a call through reflection.
        self.f.dead = if f.package == "reflect" && !self.reflect_tests { None } else { liveness::dead_variables(&self.p, f, &self.p.collecting) };
        self.f.resumable = f.frame.is_some() && self.defers.resumable.contains(&id);
        // The runtime's own allocations can start a collection, which writes globals of these packages.
        let own = |p: &str| matches!(p, "runtime" | "sync" | "internal/sync" | "unique" | "weak") || p.starts_with("internal/runtime/") || p.starts_with("runtime/");
        self.f.attributed = !own(&f.package);
        if f.frame.is_some() && self.defers.open.contains(&id) {
            self.f.open = Some(vec![]);
        }
        if self.f.dead.is_none() && !self.f.resumable {
            let wanted = |v: VarId| {
                let x = &self.p.vars[v as usize];
                x.owner == id && !x.by_ref() && !x.captured && !x.heap && self.big(x.ty) && !self.huge(x.ty) && !f.params.contains(&v) && !f.results.contains(&v)
            };
            let ranges = lifetime::ranges(&f.body, &wanted);
            self.f.ranges = ranges;
        }
        // Memory for results is in the frame of the caller, who has given nobody else its address.
        for i in 0..results.len() {
            self.f.in_frame.insert(format!("%r{i}"));
            self.f.private.insert(format!("%r{i}"));
        }
        self.load_captures(&f.captures);
        if f.c_frame {
            self.c_frame(&f.params, &f.results);
        }
        for (i, v) in f.params.iter().enumerate() {
            // Every caller passes the same literal (design/o5/05).
            let x = match self.ipo.0.get(id as usize).and_then(|c| c[i].clone()) {
                Some(e) => self.expr(&e),
                None => self.unpack_value(params[i], &format!("%p{i}")),
            };
            self.declare(*v, &x);
        }
        for v in &f.results {
            let x = &self.p.vars[*v as usize];
            if self.f.resumable && !x.heap {
                // Recovery reads results along an edge LLVM does not know.
                let (ll, a) = (self.llty(x.ty), self.p.types.size_align(x.ty).1);
                let ptr = self.alloca_ll(&ll, a);
                self.f.vars.insert(*v, Loc::Stack { ptr, volatile: true });
            } else if self.f.resumable {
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
            if self.f.resumable {
                let r = self.val(&format!("call i32 @rt_checkpoint(ptr {frame}) returns_twice"));
                let c = self.val(&format!("icmp ne i32 {r}, 0"));
                self.cond_br(&c, "deferreturn", "start");
                self.label("start");
            }
            self.stmts(&f.body);
            self.label("deferreturn");
            self.set_pos(f.end);
            match self.f.open.take() {
                Some(sites) => self.call_defers(&frame, sites),
                None => self.emit(&format!("call void @rt_defer_return(ptr {frame})")),
            }
            self.ret(&f.results, &results);
        } else {
            self.stmts(&f.body);
            self.label("return");
            self.ret(&f.results, &results);
        }
        let mut s = std::mem::take(&mut self.f);
        if f.frame.is_some() {
            s.calls.insert(String::new());
        }
        self.calls.insert(units::key(&symbol), (s.calls, s.frame_size));
        let p: Vec<_> = params.iter().enumerate().map(|(i, t)| format!(", {}{} %p{i}", self.llparam(*t), nu(self, *t))).collect();
        let out = self.out_params(&results, |i| format!(" %r{i}"));
        // The optimiser takes more than linear time on huge functions. Those without loops are initialisers
        // of tables in practice and run once. Others are parsers and interpreters, where it matters.
        // About half of the text are positions.
        let huge = s.body.len() > 2 << 20 && !s.loops;
        // The frame of a function that enters a system call is looked at during that.
        // Others want to know their caller.
        let noinline = f.noinline || ["runtime.entersyscall", "internal/runtime/sys.GetCaller"].iter().any(|n| s.body.contains(&format!("@\"{n}")));
        let attrs = if huge { " optnone noinline" } else if noinline { " noinline" } else { "" };
        // Tracebacks leave wrappers out, so they need no frame while the method runs, unless another function is in it.
        let mut attributes = self.attrs();
        if f.wrapper && s.inlines.is_empty() {
            attributes = attributes.replace(" \"disable-tail-calls\"=\"true\"", "");
        }
        if f.nosplit {
            attributes = attributes.replace(" \"split-stack\"", "") + " \"gc-leaf-function\"";
        }
        // As in the oracle, loops of the runtime are not preempted: it relies on that (isAsyncSafePoint).
        let gc = if f.nosplit || in_runtime(&f.package) { "" } else { GC };
        // A section of its own lets the linker drop unused functions.
        let text = format!(
            "define hidden {CC} {ret_nu}{} {symbol}(ptr nest noalias readonly %ctx{out}{}) {attributes}{attrs} section \".text.go.{:x}\" {gc} !dbg {} {{\nallocas:\n{}  br label %entry\nentry:\n{}}}\n",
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

    /// Level B of design/o2/01-defers.md: calls the deferred functions that have been registered, newest first.
    fn call_defers(&mut self, frame: &str, sites: Vec<(String, FuncId, bool)>) {
        let saved = self.val("call ptr @rt_defer_begin()");
        let head = self.offset(frame, 72);
        for (record, thunk, direct) in sites.into_iter().rev() {
            let (call, next) = (self.new_label("defer"), self.new_label("next"));
            let h = self.val(&format!("load ptr, ptr {head}"));
            let c = self.val(&format!("icmp eq ptr {h}, {record}"));
            self.cond_br(&c, &call, &next);
            self.label(&call);
            let n = self.val(&format!("load ptr, ptr {record}"));
            self.emit(&format!("store ptr {n}, ptr {head}"));
            let t = self.offset(&record, 8);
            let ctx = if direct && self.p.funcs[thunk as usize].captures.is_empty() { "null".to_string() } else { self.val(&format!("load ptr, ptr {t}")) };
            let code = self.symbol(thunk);
            self.emit(&format!("call void {code}(ptr nest {ctx})"));
            self.br(&next);
            self.label(&next);
        }
        self.emit(&format!("call void @rt_defer_end(ptr {frame}, ptr {saved})"));
    }

    /// Call-site attributes for a call of the runtime, see design/o2/02-runtime-calls.md.
    pub(crate) fn effects(&self, e: Effects) -> &'static str {
        if !self.f.attributed {
            return "";
        }
        match e {
            Effects::Read => " memory(read)",
            Effects::Hidden => " memory(read, inaccessiblemem: readwrite)",
            Effects::Args => " memory(read, argmem: readwrite, inaccessiblemem: readwrite)",
        }
    }
    /// The attributes of the result of an allocation.
    pub(crate) fn fresh_result(&self) -> &'static str {
        if self.f.attributed { "noalias nonnull" } else { "nonnull" }
    }

    /// The ABI0 entry `entry` of a Go function that assembly calls (design/goasm/03): the address of the caller's argument area
    /// goes to `body`, which reads the arguments, calls and writes the results; the stack is aligned for it.
    fn abi0_entry(&mut self, entry: &str, body: &str) {
        let code = ["lea 8(%rsp), %rdi", "push %rbp", "mov %rsp, %rbp", "and $$-16, %rsp", "call ${0:P}", "mov %rbp, %rsp", "pop %rbp", "ret"].join("\\0A");
        let entry = quoted(entry);
        let text = format!("define hidden void {entry}() naked nounwind {{\n  call void asm sideeffect \"{code}\", \"s\"(ptr {body})\n  unreachable\n}}\n");
        let decl = format!("declare void {entry}() nounwind\n");
        self.defs.insert(units::key(&entry), units::Def::plain("data", &text, &decl));
    }

    /// The thunk that calls the assembly function `target` (ABI0) with the argument area that its parameter points to, `size` bytes
    /// (design/goasm/03): it keeps the registers of the C ABI, which ABI0 code does not, copies the area onto the stack, where ABI0
    /// expects the arguments, calls, and copies the results back.
    fn abi0_thunk(&mut self, symbol: &str, target: &str, size: u64) {
        let slot = size.next_multiple_of(8);
        // 8 modulo 16 after six pushes, so that the callee starts as after a call from aligned code.
        let reserve = (slot + 8).next_multiple_of(16) + 8;
        let body = [
            "push %rbp".to_string(), "mov %rsp, %rbp".into(), "push %rbx".into(), "push %r12".into(), "push %r13".into(), "push %r14".into(), "push %r15".into(),
            format!("sub $${reserve}, %rsp"), format!("mov %rdi, {slot}(%rsp)"),
            "mov %rdi, %rsi".into(), "mov %rsp, %rdi".into(), format!("mov $${size}, %rcx"), "rep movsb".into(),
            "call ${0:P}".into(),
            format!("mov {slot}(%rsp), %rdi"), "mov %rsp, %rsi".into(), format!("mov $${size}, %rcx"), "rep movsb".into(),
            format!("add $${reserve}, %rsp"), "pop %r15".into(), "pop %r14".into(), "pop %r13".into(), "pop %r12".into(), "pop %rbx".into(), "pop %rbp".into(), "ret".into(),
        ]
        .join("\\0A");
        let (name, target) = (target.to_string(), quoted(target));
        self.externals.entry(name).or_insert_with(|| format!("declare void {target}()\n"));
        let text = format!(
            "define hidden {CC} void {symbol}(ptr nest %c, ptr %area) naked nounwind \"gc-leaf-function\" {{\n  call void asm sideeffect \"{body}\", \"s\"(ptr {target})\n  unreachable\n}}\n"
        );
        let decl = format!("declare hidden {CC} void {symbol}(ptr nest, ptr) nounwind\n");
        self.defs.insert(units::key(symbol), units::Def::plain("data", &text, &decl));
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
        let outs = self.outs(tys);
        for (i, (v, t)) in vals.iter().zip(tys).enumerate().filter(|x| outs[x.0]) {
            self.store(*t, v, &format!("%r{i}"));
        }
        let (vals, tys): (Vec<_>, Vec<_>) = vals.iter().zip(tys).zip(&outs).filter(|x| !x.1).map(|((v, t), _)| (v.clone(), *t)).unzip();
        let vals: Vec<_> = vals.iter().zip(&tys).map(|(v, t)| self.pack(*t, v)).collect();
        match vals.len() {
            0 => self.term("ret void"),
            1 => {
                let t = self.llresult(tys[0]);
                self.term(&format!("ret {t} {}", vals[0]));
            }
            _ => {
                let agg = self.llty_results(&tys);
                let mut acc = "poison".to_string();
                for (i, (v, t)) in vals.iter().zip(&tys).enumerate() {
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
            let (ll, (size, a)) = (self.llty(x.ty), self.p.types.size_align(x.ty));
            self.f.frame_size += size;
            let ptr = self.alloca_ll(&ll, a);
            self.keep_whole(&ptr, size);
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
        // Functions push rax just to align the stack. Other scratch registers must not be listed: what they
        // hold would be moved to the stack here.
        let regs = ["ax", "bx"].map(|r| (format!("e{r}"), format!("r{r}"))).into_iter();
        let regs: Vec<_> = regs.chain((12..16).map(|n| (format!("r{n}d"), format!("r{n}")))).collect();
        let clear: Vec<_> = regs.iter().map(|(r, _)| format!("xorl %{r}, %{r}")).collect();
        let clobbers: String = regs.iter().map(|(_, r)| format!("~{{{r}}},")).collect();
        self.emit(&format!("call void asm sideeffect \"{}\", \"{clobbers}~{{dirflag}},~{{fpsr}},~{{flags}}\"()", clear.join("; ")));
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
        // A call of a Go function.
        let (mut go_call, mut unknown) = (None, "");
        if let Some(((dst, callee), args)) = s.split_once("(ptr nest ").and_then(|(head, args)| Some((head.split_once("call ")?, args))) {
            let args = args.strip_prefix("null").map_or(args.to_string(), |a| format!("poison{a}"));
            let target = callee.rsplit_once(" @").map_or(String::new(), |c| units::key(c.1));
            if target.is_empty() {
                // It may be without a check of the stack, see `drop_checks`, so loops need a poll besides such calls.
                unknown = " \"gc-leaf-function\"";
            }
            if !self.f.calls.contains(&target) {
                self.f.calls.insert(target);
            }
            go_call = Some(format!("{dst}call {CC} {callee}(ptr nest {args}"));
        }
        let s = go_call.as_deref().unwrap_or(s);
        // Merged calls have no line.
        let call = (s.starts_with("call ") || s.contains(" = call ")) && !s.contains("@llvm.");
        self.resolve_pos();
        let here = units::Location { at: self.f.line, file: self.f.file, inline: self.f.inline };
        if self.f.locations.last() != Some(&here) {
            self.f.locations.push(here);
        }
        format!("  {s}{unknown}{}, !dbg {}\n", if call { " nomerge" } else { "" }, units::location(self.f.locations.len() - 1))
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
    /// The samples of the heaviest line of some statements of the current function.
    fn weight(&self, list: &[Stmt]) -> i64 {
        fn walk(list: &[Stmt], f: &mut dyn FnMut(u32)) {
            for s in list {
                match s {
                    Stmt::At(pos) => f(*pos),
                    Stmt::Inlined { .. } => {} // the line of the call has all its samples
                    _ => s.blocks(&mut |b| walk(b, f)),
                }
            }
        }
        let Some(p) = &self.profile else { return 0 };
        let (name, start) = match self.f.inline.checked_sub(1).map(|i| &self.f.inlines[i]) {
            Some(x) => (&x.name, x.line),
            None => (&self.f.name, self.f.start),
        };
        let Some(lines) = p.lines.get(name) else { return 0 };
        let mut max = 0;
        walk(list, &mut |pos| {
            let line = self.map.borrow().position(pos).line as i64 - start as i64;
            max = max.max(lines.get(&line).copied().unwrap_or(0));
        });
        max
    }
    /// The same with what the profile says about both sides.
    fn cond_br_weighted(&mut self, c: &str, a: &str, b: &str, (x, y): (i64, i64)) {
        if x == y {
            return self.cond_br(c, a, b);
        }
        let shift = (64 - x.max(y).leading_zeros()).saturating_sub(30);
        self.term(&format!("br i1 {c}, label %{a}, label %{b}, !prof !{{!\"branch_weights\", i32 {}, i32 {}}}", (x >> shift) + 1, (y >> shift) + 1));
    }
    fn cond_br(&mut self, c: &str, a: &str, b: &str) {
        self.term(&format!("br i1 {c}, label %{a}, label %{b}"));
    }
    /// Calls the noreturn function `call` if `c` holds.
    fn check(&mut self, c: &str, call: &str) {
        let (bad, ok) = (self.new_label("bad"), self.new_label("ok"));
        self.cond_br(c, &bad, &ok);
        self.label(&bad);
        self.emit(&format!("call void {call}{}", panics()));
        self.term("unreachable");
        self.label(&ok);
    }
    fn alloca_ll(&mut self, ll: &str, align: u64) -> String {
        self.f.tmp += 1;
        let t = format!("%a{}", self.f.tmp);
        writeln!(self.f.allocas, "  {t} = alloca {ll}, align {}", align.max(1)).unwrap();
        t
    }
    /// Keeps LLVM from splitting a large variable into its words. They would become hundreds of values, which
    /// are all moved between their places on the stack wherever control flow joins, as in the loops of
    /// parsers made by yacc. The oracle does not do that for more than 4 words (CanSSA in ssagen/ssa.go).
    /// dyigo_llvm removes the calls.
    fn keep_whole(&mut self, p: &str, size: u64) {
        if size > WHOLE {
            writeln!(self.f.allocas, "  call void @dyigo.whole(ptr {p})").unwrap();
        }
    }
    /// Memory for a temporary value of type `t`.
    fn alloca(&mut self, t: Ty) -> String {
        if self.huge(t) {
            return self.new_object(t);
        }
        let (ll, (size, a)) = (self.llty(t), self.p.types.size_align(t));
        self.f.frame_size += size;
        let p = self.alloca_ll(&ll, a);
        self.keep_whole(&p, size);
        self.f.private.insert(p.clone());
        if self.f.dead.is_some() && self.p.types.has_pointers(t) {
            self.f.temps.push((p.clone(), size));
        }
        p
    }
    /// The same for a value that nothing needs after the current statement. LLVM can then put
    /// several into the same place.
    fn temp(&mut self, t: Ty) -> String {
        let a = self.alloca(t);
        let size = self.p.types.size_align(t).0;
        if self.f.scoped.is_some() && size > 0 && !self.huge(t) {
            self.emit(&format!("call void @llvm.lifetime.start.p0(i64 {size}, ptr {a})"));
            self.f.scoped.as_mut().unwrap().push((size, a.clone()));
        }
        a
    }
    fn offset(&mut self, p: &str, off: u64) -> String {
        if off == 0 {
            return p.to_string();
        }
        // Other modules do not know the size of a global.
        let inbounds = if p.starts_with('@') { "" } else { "inbounds " };
        let a = self.val(&format!("getelementptr {inbounds}i8, ptr {p}, i64 {off}"));
        self.derive(p, &a);
        a
    }
    /// Is the pointer certainly not nil?
    fn not_nil(&self, e: &Expr) -> bool {
        match &e.kind {
            // What it is part of has been checked.
            ExprKind::Addr(_) | ExprKind::New(_) | ExprKind::Func(_) | ExprKind::Closure(_) => true,
            ExprKind::Var(v) => self.f.not_nil.contains(v) || self.f.after_calls.contains(v),
            ExprKind::Convert(x) => matches!(self.p.types.ukind(x.ty), Kind::Pointer(_)) && self.not_nil(x),
            _ => false,
        }
    }
    /// Checks `p`, the value of `e`.
    /// Parameters that every caller of a function with known callers sets to the same literal (design/o5/05), and parameters that
    /// a function never reads, for which callers pass zero (design/o5/06).
    fn interprocedural(&self) -> (Vec<Vec<Option<Expr>>>, Vec<Vec<bool>>) {
        let known = dyigo_tir::callers::known_callers(&self.p);
        let mut consts = dyigo_tir::callers::constant_args(&self.p, &known);
        let mut used = vec![false; self.p.vars.len()];
        // Variants of functions take the memory of their caller as the first parameter, which only `Storage::Caller` refers to.
        fn expr(e: &Expr, used: &mut Vec<bool>, caller: &mut bool) {
            if let ExprKind::Var(v) = e.kind {
                used[v as usize] = true;
            }
            *caller |= matches!(e.mem, Storage::Caller(_));
            e.children(&mut |x| expr(x, used, caller));
        }
        for f in &self.p.funcs {
            let mut caller = false;
            walk(&f.body, &mut |s| {
                s.dsts(&mut |v| used[v as usize] = true);
                s.exprs(&mut |e| expr(e, &mut used, &mut caller));
                caller |= matches!(
                    s,
                    Stmt::MakeSlice { mem: Storage::Caller(_), .. } | Stmt::MakeMap { mem: Storage::Caller(_), .. }
                        | Stmt::Append { mem: Storage::Caller(_), .. } | Stmt::Defer { mem: Storage::Caller(_), .. }
                );
            });
            if caller {
                if let Some(p) = f.params.first() {
                    used[*p as usize] = true;
                }
            }
            for v in f.captures.iter().chain(f.frame.iter()).chain(f.token.iter()) {
                used[*v as usize] = true;
            }
        }
        // Functions whose bodies emit does not take from TIR read their parameters in ways not seen here.
        let opaque = |f: &Func| {
            f.external || f.abi0.is_some() || f.abi0_entry.is_some() || f.c_frame || in_runtime(&f.package) || self.intrinsics.contains_key(&f.symbol)
                || f.body.is_empty()
        };
        let unused: Vec<Vec<bool>> = self.p.funcs.iter().map(|f| f.params.iter().map(|v| !opaque(f) && !used[*v as usize]).collect()).collect();
        for (i, f) in self.p.funcs.iter().enumerate() {
            for (k, c) in consts[i].iter_mut().enumerate() {
                let v = &self.p.vars[f.params[k] as usize];
                if opaque(f) || v.by_ref() || v.reassigned || c.as_ref().is_some_and(|e| e.ty != v.ty) {
                    *c = None;
                }
            }
        }
        if std::env::var_os("DYIGO_IPO_STATS").is_some() {
            let n: usize = consts.iter().map(|v| v.iter().filter(|c| c.is_some()).count()).sum();
            let u: usize = unused.iter().map(|v| v.iter().filter(|c| **c).count()).sum();
            eprintln!("ipo: {n} parameters with a constant from all callers; {u} parameters never read");
        }
        (consts, unused)
    }
    fn check_pointer(&mut self, e: &Expr, p: &str) {
        if !self.not_nil(e) {
            self.nil_check(p);
        }
    }
    fn nil_check(&mut self, p: &str) {
        // The runtime does not dereference nil, other than by mistake, which is a fault.
        if p.starts_with('@') || self.f.runtime {
            return;
        }
        let p = null(p);
        let c = self.val(&format!("icmp eq ptr {p}, null"));
        let (bad, ok) = (self.new_label("bad"), self.new_label("ok"));
        // LLVM's pass ImplicitNullChecks may leave the check to the processor, see crates/rt/src/signal.rs.
        self.term(&format!("br i1 {c}, label %{bad}, label %{ok}, !make.implicit !{{}}"));
        self.label(&bad);
        self.emit(&format!("call void @rt_panic_nil(ptr nest null){}", panics()));
        self.term("unreachable");
        self.label(&ok);
    }
    /// A zeroed object of type `t`.
    fn object(&mut self, t: Ty, mem: Storage) -> String {
        let (size, align) = self.p.types.size_align(t);
        if let Storage::Caller(off) = mem {
            // Like the own frame: no barriers, since the collector scans the stack as a whole.
            let p = self.offset("%p0", off);
            self.f.in_frame.insert(p.clone());
            self.clear(&p, size);
            return p;
        }
        if mem != Storage::Stack || size == 0 {
            return self.new_object(t);
        }
        let ll = self.llty(t);
        self.f.frame_size += size;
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

    /// Values of these types are passed around by address: those of more than four registers.
    fn big(&self, t: Ty) -> bool {
        if !matches!(self.p.types.ukind(t), Kind::Array(..) | Kind::Struct(_)) {
            return false;
        }
        if let Some(b) = self.bigs.borrow().get(&t) {
            return *b;
        }
        let b = self.registers(t) > 4;
        self.bigs.borrow_mut().insert(t, b);
        b
    }
    /// The number of registers for the parts of a value.
    fn registers(&self, t: Ty) -> i64 {
        match self.p.types.ukind(t) {
            Kind::Struct(f) => f.iter().map(|f| self.registers(f.ty)).fold(0, i64::saturating_add),
            Kind::Array(0, _) => 0,
            Kind::Array(n, e) => self.registers(*e).saturating_mul(*n),
            Kind::Slice(_) => 3,
            Kind::Interface(_) | Kind::Basic(Basic::String | Basic::Complex64 | Basic::Complex128) => 2,
            _ => 1,
        }
    }
    /// What the type of a parameter is. Nothing modifies big values while the function runs.
    fn llparam(&self, t: Ty) -> String {
        if self.big(t) { "ptr noalias nocapture readonly".into() } else { self.packed(t).unwrap_or_else(|| self.llty(t)) }
    }
    /// The type that a struct with several small fields in a word is passed and returned as, so that
    /// each word takes one register.
    fn packed(&self, t: Ty) -> Option<String> {
        if !matches!(self.p.types.ukind(t), Kind::Array(..) | Kind::Struct(_)) || self.big(t) {
            return None;
        }
        let words = self.p.types.size_align(t).0.div_ceil(8) as usize;
        if self.registers(t) <= words as i64 {
            return None;
        }
        let mut list = vec![String::new(); words];
        self.words(t, 0, &mut list);
        // Only padding.
        list.iter_mut().filter(|w| w.is_empty()).for_each(|w| *w = "i64".into());
        Some(format!("{{{}}}", list.join(", ")))
    }
    /// The type of each word of a value: that of a part that fills it, or i64.
    fn words(&self, t: Ty, off: u64, out: &mut [String]) {
        match self.p.types.ukind(t) {
            Kind::Struct(f) => f.iter().zip(self.p.types.struct_layout(t).0).for_each(|(f, o)| self.words(f.ty, off + o, out)),
            Kind::Array(n, e) => {
                let size = self.p.types.size_align(*e).0;
                (0..if size == 0 { 0 } else { *n as u64 }).for_each(|i| self.words(*e, off + i * size, out));
            }
            _ => {
                let (size, i) = (self.p.types.size_align(t).0, (off / 8) as usize);
                match self.p.types.ukind(t) {
                    Kind::Slice(_) => out[i..i + 3].clone_from_slice(&["ptr".into(), "i64".into(), "i64".into()]),
                    Kind::Interface(_) => out[i..i + 2].fill("ptr".into()),
                    Kind::Basic(Basic::String) => out[i..i + 2].clone_from_slice(&["ptr".into(), "i64".into()]),
                    Kind::Basic(Basic::Complex128) => out[i..i + 2].fill("double".into()),
                    _ if size == 8 && off % 8 == 0 => out[i] = if self.p.types.basic(t) == Some(Basic::Complex64) { "i64".into() } else { self.llty(t) },
                    // Complex numbers can lie across two words.
                    _ if size > 0 => out[i..=((off + size - 1) / 8) as usize].fill("i64".into()),
                    _ => {}
                }
            }
        }
    }
    /// A value of type `t` as it is passed, and back.
    fn pack(&mut self, t: Ty, v: &str) -> String {
        match self.packed(t) {
            Some(ll) => self.reinterpret(t, v, &self.llty(t), &ll),
            None => v.into(),
        }
    }
    fn unpack_value(&mut self, t: Ty, v: &str) -> String {
        match self.packed(t) {
            Some(ll) => self.reinterpret(t, v, &ll, &self.llty(t)),
            None => v.into(),
        }
    }
    fn reinterpret(&mut self, t: Ty, v: &str, from: &str, to: &str) -> String {
        let words = self.p.types.size_align(t).0.div_ceil(8);
        let a = self.alloca_ll(&format!("[{words} x i64]"), 8);
        self.emit(&format!("store {from} {v}, ptr {a}, align 8"));
        self.val(&format!("load {to}, ptr {a}, align 8"))
    }
    /// Which results of a function are stored where parameters say: big ones, and others if not all fit in
    /// the registers. LLVM would also return those in memory, but with the address in rax, where the
    /// slow path of the check of the stack puts the closure context.
    fn outs(&self, results: &[Ty]) -> Vec<bool> {
        const REGISTERS: usize = 4; // of each kind
        let mut outs: Vec<bool> = results.iter().map(|t| self.big(*t) && !self.by_address(*t)).collect();
        let counts: Vec<_> = results.iter().map(|t| self.result_registers(*t)).collect();
        loop {
            let left = || counts.iter().enumerate().filter(|x| !outs[x.0]);
            let (ints, floats) = left().fold((0, 0), |s, x| (s.0 + x.1.0, s.1 + x.1.1));
            let largest = match () {
                _ if ints > REGISTERS => left().max_by_key(|x| x.1.0),
                _ if floats > REGISTERS => left().max_by_key(|x| x.1.1),
                _ => return outs,
            };
            let i = largest.unwrap().0;
            outs[i] = true;
        }
    }
    /// The registers for integers and for floats that a result needs.
    fn result_registers(&self, t: Ty) -> (usize, usize) {
        if self.by_address(t) {
            return (1, 0);
        }
        if let Some(ll) = self.packed(t) {
            let floats = ll.matches("double").count();
            return (ll.matches(',').count() + 1 - floats, floats);
        }
        let sum = |a: (usize, usize), b: (usize, usize)| (a.0 + b.0, a.1 + b.1);
        match self.p.types.ukind(t) {
            Kind::Struct(f) => f.iter().map(|f| self.result_registers(f.ty)).fold((0, 0), sum),
            Kind::Array(n, e) => (0..*n).map(|_| self.result_registers(*e)).fold((0, 0), sum),
            Kind::Slice(_) => (3, 0),
            Kind::Interface(_) | Kind::Basic(Basic::String) => (2, 0),
            Kind::Basic(Basic::Complex64 | Basic::Complex128) => (0, 2),
            Kind::Basic(Basic::Float32 | Basic::Float64) => (0, 1),
            _ => (1, 0),
        }
    }
    /// The parameters for results, in front of the others.
    fn out_params(&self, results: &[Ty], name: impl Fn(usize) -> String) -> String {
        let outs = self.outs(results).into_iter().enumerate().filter(|r| r.1);
        outs.map(|(i, _)| format!(", ptr noalias nocapture writeonly{}", name(i))).collect()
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
        if self.by_address(t) { "ptr".into() } else { self.packed(t).unwrap_or_else(|| self.llty(t)) }
    }
    fn llty_results(&self, v: &[Ty]) -> String {
        let v: Vec<_> = v.iter().copied().zip(self.outs(v)).filter(|x| !x.1).map(|x| x.0).collect();
        match &v[..] {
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
            let a = self.temp(t);
            self.store(t, p, &a);
            return a;
        }
        let ll = self.llty(t);
        // Lengths and capacities are in [0, 2^63): word by word, since an aggregate cannot carry it (design/o3/08-length-facts.md).
        let words = match self.p.types.ukind(t) {
            Kind::Slice(_) => 3,
            Kind::Basic(Basic::String) => 2,
            _ => 0,
        };
        if words > 0 {
            let base = self.val(&format!("load ptr, ptr {p}, align 8"));
            let mut parts = vec![("ptr", base)];
            for i in 1..words {
                let a = self.offset(p, i * 8);
                parts.push(("i64", self.val(&format!("load i64, ptr {a}, align 8, !range !{{i64 0, i64 -9223372036854775808}}, !noundef !{{}}"))));
            }
            let parts: Vec<(&str, &str)> = parts.iter().map(|(t, v)| (*t, v.as_str())).collect();
            return self.aggregate(&ll, &parts);
        }
        let align = self.p.types.size_align(t).1;
        if let Some((size, a)) = self.deref_size(t) {
            return self.val(&format!("load {ll}, ptr {p}, align {align}, !dereferenceable_or_null !{{i64 {size}}}, !align !{{i64 {a}}}"));
        }
        self.val(&format!("load {ll}, ptr {p}, align {align}"))
    }
    /// For a pointer to a struct with pointers of 8 to 512 bytes, whose last field has a size: the size and alignment that LLVM
    /// may assume of what it points to, unless it is nil (design/llvm-hints/06). With pointers, the collector and checkptr
    /// require a real object of that type; a trailing field of size 0 makes Go's size larger than that of C's overlays.
    fn deref_size(&self, t: Ty) -> Option<(u64, u64)> {
        let Kind::Pointer(e) = *self.p.types.ukind(t) else { return None };
        let Kind::Struct(f) = self.p.types.ukind(e) else { return None };
        let (size, align) = self.p.types.size_align(e);
        let last = f.last().map_or(0, |f| self.p.types.size_align(f.ty).0);
        (self.p.types.has_pointers(e) && (8..=512).contains(&size) && last > 0 && std::env::var_os("DYIGO_NO_DEREF").is_none()).then_some((size, align))
    }
    fn deref_hint(&self, t: Ty) -> Option<String> {
        self.deref_size(t).map(|(size, align)| format!("dereferenceable_or_null({size}) align {align}"))
    }
    fn to_first_class(&mut self, t: Ty, v: &str) -> String {
        if self.by_address(t) && !self.huge(t) {
            let p = self.new_object(t);
            self.store_new(t, v, &p);
            return p;
        }
        v.to_string()
    }
    /// Puts a value in memory and returns its address.
    fn spill(&mut self, t: Ty, v: &str) -> String {
        if self.big(t) {
            return v.to_string();
        }
        let a = self.temp(t);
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

/// Does the code call nothing that could ask for its callers?
fn calls_nothing(body: &[Stmt]) -> bool {
    let mut found = false;
    walk(body, &mut |s| {
        found |= !matches!(
            s,
            Stmt::At(_) | Stmt::Declare(..) | Stmt::Assign(..) | Stmt::If(..) | Stmt::Loop { .. } | Stmt::Block { .. } | Stmt::Inlined { .. }
                | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Label(_) | Stmt::Goto(_) | Stmt::Return
        );
    });
    !found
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
fn count_globals(e: &Expr, globals: &[Global], read_only: &HashSet<String>, n: &mut usize) {
    if let ExprKind::Global(g) = e.kind {
        *n += read_only.contains(&globals[g as usize].symbol) as usize;
    }
    e.children(&mut |x| count_globals(x, globals, read_only, n));
}

fn global_name(g: &Global) -> String {
    if g.foreign { quoted(&g.symbol) } else { quoted(&format!("var.{}", g.symbol)) }
}
/// Does the package belong to the runtime, whose loops must not be preempted?
fn in_runtime(package: &str) -> bool {
    package == "runtime" || package.starts_with("internal/runtime/")
}
/// Is it a function or method of the interface of its package?
fn exported(symbol: &str) -> bool {
    symbol.rsplit('.').next().is_some_and(|n| n.starts_with(|c: char| c.is_uppercase()))
}
fn null(p: &str) -> &str {
    if p == "zeroinitializer" { "null" } else { p }
}
