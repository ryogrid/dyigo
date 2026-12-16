//! Lowering of checked packages to TIR: monomorphisation, implicit
//! conversions, order of evaluation, closures, static initialisation.
//! Oracle: cmd/compile/internal/{noder,walk,rangefunc,staticinit}.

mod builtin;
mod call;
mod expr;
mod konst;
mod link;
mod rangefunc;
mod stat;
mod stmt;
mod types;

use dyigo_syntax::ast::{self, File, FuncDecl, FuncType};
use dyigo_syntax::{Error, Pos};
use dyigo_tir::*;
use dyigo_types2 as t2;
use dyigo_types2::{Checker, ObjId, ObjKind};
use dyigo_syntax::hash::HashMap;
use std::rc::Rc;

/// A checked package, as input of the lowering.
pub struct Package {
    pub id: t2::PkgId,
    pub files: Vec<&'static File>,
    pub init_order: Vec<t2::Initializer>,
    /// Names and contents of the files for variables with `//go:embed`, by the position of
    /// their declaration.
    pub embeds: Vec<(Pos, Vec<(String, Vec<u8>)>)>,
}

/// The functions that the program's assembly defines, and the symbols it refers to ("path.name", design/goasm).
#[derive(Default)]
pub struct Assembly {
    pub defs: dyigo_syntax::hash::HashSet<String>,
    pub refs: Vec<String>,
    /// The packages with assembly, as the assembler names them ("main" for package main).
    pub packages: Vec<String>,
}

pub type TE = dyigo_tir::Expr;
pub type Tv = t2::TypeAndValue;

/// Type arguments in force: type parameter handles to concrete types.
#[derive(Default)]
pub(crate) struct Env {
    /// Distinguishes environments in caches; 0 if there are no type arguments.
    key: u32,
    map: HashMap<t2::Ty, Ty>,
}

impl Env {
    fn targs(&self) -> Vec<Ty> {
        self.map.values().copied().collect()
    }
}

/// How a statement leaves the current point, see `rangefunc.rs`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Jump {
    Break(LabelId),
    Continue(LabelId),
    Goto(LabelId),
    /// Ends the range-over-func loop whose body is the function of that depth.
    EndRange,
    Return,
}

#[derive(Clone)]
pub(crate) struct Target {
    label: Option<String>,
    brk: (Jump, usize),
    cont: Option<(Jump, usize)>,
}

/// State of one function being lowered. Closures nest.
pub(crate) struct FuncCtx {
    id: FuncId,
    /// Stack of statement lists under construction.
    blocks: Vec<Vec<Stmt>>,
    /// Position in force at the end of the innermost list; 0 if not known.
    at: Pos,
    /// Set for the body of a range-over-func loop.
    range: Option<rangefunc::RangeBody>,
    /// Index in `fx` of the source-level function this is a part of: itself
    /// except for bodies of range-over-func loops and thunks.
    real: usize,
    targets: Vec<Target>,
    labels: HashMap<String, LabelId>,
    /// The number of loops around the current point.
    depth: u32,
    /// File version before 1.22: loop variables are shared by all iterations.
    old_loops: bool,
}

pub struct Lower<'a> {
    c: &'a mut Checker,
    /// Functions without body that code generation implements.
    known: &'a dyigo_syntax::hash::HashSet<String>,
    /// What the program's assembly defines and uses (design/goasm).
    asm: &'a Assembly,
    p: Program,
    errors: Vec<Error>,
    env: Rc<Env>,
    env_keys: HashMap<Vec<Ty>, u32>,

    // types.rs
    type_cache: HashMap<(u32, t2::Ty), Ty>,
    named: HashMap<(t2::Ty, Vec<Ty>, u32), Ty>,
    named_info: Vec<types::NamedInfo>,

    /// Symbols of functions and how often they were wanted.
    symbols: HashMap<String, u32>,
    /// Closures by enclosing function and kind; with kind "" for closures themselves.
    closure_counts: HashMap<(FuncId, &'static str), u32>,
    package_order: HashMap<String, usize>,
    /// Hidden variables of the current package.
    statics: u32,
    decls: HashMap<ObjId, (&'static FuncDecl, GoFile)>,
    /// Numbers of the init functions in their packages.
    init_numbers: HashMap<ObjId, usize>,
    instances: HashMap<(ObjId, Vec<Ty>), FuncId>,
    queue: Vec<(FuncId, ObjId, Rc<Env>)>,
    globals: HashMap<ObjId, GlobalId>,
    /// Types converted to interfaces whose method tables are not built yet.
    iface_queue: Vec<Ty>,
    /// Numbers of types declared in functions.
    type_gens: HashMap<ObjId, u32>,
    live: types::Live,
    /// Functions taking the receiver first, by type and method.
    direct_methods: HashMap<(Ty, String), FuncId>,
    links: link::Links,
    /// Import path of the package of the function being lowered.
    package: String,

    /// The function being lowered and the closures around the current point.
    fx: Vec<FuncCtx>,
    /// Variables of the outermost function and its closures.
    vars: HashMap<ObjId, VarId>,
    /// For each variable, the `FuncCtx::depth` of its declaration.
    var_depths: Vec<u32>,
    /// Position of the statement or expression being lowered.
    at: Pos,
    next_label: LabelId,
}

#[derive(Clone, Copy)]
struct GoFile {
    old_loops: bool,
}

/// Lowers a program. `packages` are in dependency order; the last one is main, or a `library`
/// of which all functions are wanted.
pub fn lower(c: &mut Checker, packages: &[Package], known: &dyigo_syntax::hash::HashSet<String>, asm: &Assembly, library: bool) -> Result<Program, Vec<Error>> {
    let mut l = Lower {
        c, known, asm, p: Program::default(), errors: vec![], env: Rc::default(), env_keys: HashMap::default(), type_cache: HashMap::default(),
        named: HashMap::default(), named_info: vec![], symbols: HashMap::default(), closure_counts: HashMap::default(), package_order: HashMap::default(), statics: 0, decls: HashMap::default(), init_numbers: HashMap::default(), instances: HashMap::default(), queue: vec![],
        globals: HashMap::default(), iface_queue: vec![], type_gens: HashMap::default(), live: Default::default(), direct_methods: HashMap::default(), links: Default::default(), package: String::new(), fx: vec![], vars: HashMap::default(), var_depths: vec![], at: 0, next_label: 0,
    };
    l.program(packages, library);
    if library {
        l.errors.clear(); // functions that only compilers implement
    }
    if l.errors.is_empty() { Ok(l.p) } else { Err(l.errors) }
}

impl Lower<'_> {
    pub(crate) fn unsupported(&mut self, pos: Pos, what: &str) {
        let msg = format!("unsupported: {what}");
        if !self.errors.iter().any(|e| e.pos == pos && e.msg == msg) {
            self.errors.push(Error { pos, msg });
        }
    }

    fn program(&mut self, packages: &[Package], library: bool) {
        for p in packages {
            let mut inits = 0..;
            for f in &p.files {
                let v = self.c.versions.get(&f.pos).copied().unwrap_or_default();
                let gf = GoFile { old_loops: v.is_valid() && v < t2::version::GO1_22 };
                for d in &f.decls {
                    if let ast::Decl::Func(d) = d {
                        if let Some(o) = self.c.info.defs.get(&d.name.pos) {
                            self.decls.insert(*o, (d, gf));
                            if d.recv.is_none() && d.name.name == "init" {
                                self.init_numbers.insert(*o, inits.next().unwrap());
                            }
                        }
                    }
                }
            }
        }
        self.p.types.packages = packages.iter().map(|p| (self.c.package(p.id).path.clone(), self.c.package(p.id).name.to_string())).collect();
        self.package_order = packages.iter().enumerate().map(|(i, p)| (self.c.package(p.id).path.clone(), i)).collect();
        self.number_types();
        self.collect_links(packages);
        self.runtime_functions();
        let mut inits = vec![];
        for p in packages {
            self.package = self.c.package(p.id).path.clone();
            self.statics = 0;
            self.package_init(p, &mut inits);
        }
        // All initialisers, then main.
        inits.extend(self.runtime_function("runtime.rtInitDone"));
        let start = self.new_func("go.start", "go.start");
        self.p.funcs[start as usize].wrapper = true;
        self.p.start = start;
        self.enter(start, false);
        for f in inits {
            self.p.funcs[f as usize].noinline = true;
            self.push(Stmt::Call { dsts: vec![], callee: Callee::Static(f), args: vec![], link: Link::Known });
        }
        let main = packages.last().expect("no packages");
        if library {
            for d in main.files.iter().flat_map(|f| &f.decls) {
                let ast::Decl::Func(d) = d else { continue };
                let Some(o) = self.c.info.defs.get(&d.name.pos).copied() else { continue };
                let sig = self.c.sig(self.c.obj_type(o));
                if sig.rparams.len() + sig.tparams.len() == 0 && d.body.is_some() {
                    self.func_instance(o, vec![]);
                }
            }
        } else {
            let scope = self.c.package(main.id).scope;
            let m = self.c.scope_lookup(scope, "main");
            let m = self.func_instance(m, vec![]);
            self.p.funcs[m as usize].noinline = true;
            self.push(Stmt::Call { dsts: vec![], callee: Callee::Static(m), args: vec![], link: Link::Known });
        }
        self.leave();
        self.asm_references(packages);
        self.asm_headers(packages);

        // Functions reachable from there, and methods reachable through interfaces.
        loop {
            if let Some((id, obj, env)) = self.queue.pop() {
                self.func_body(id, obj, env);
            } else if let Some(t) = self.iface_queue.pop() {
                self.live_type(t);
            } else if !self.live_methods() {
                break;
            }
        }
    }

    /// Numbers the types declared in functions, in the order of the source of each
    /// package. Oracle: collectDecls in cmd/compile/internal/noder/writer.go.
    fn number_types(&mut self) {
        let local = |o: &ObjId| {
            let x = self.c.obj(*o);
            // Only objects of packages have an order.
            x.order == 0 && x.pkg.is_some() && matches!(self.c.ty(x.typ), t2::Type::Named(n) if matches!(x.kind, t2::ObjKind::TypeName) && n.obj == *o)
        };
        let mut types: Vec<_> = self.c.info.defs.iter().filter(|d| local(d.1)).map(|(pos, o)| (*pos, *o)).collect();
        types.sort();
        let mut next: HashMap<t2::PkgId, u32> = HashMap::default();
        for (_, o) in types {
            let n = next.entry(self.c.obj(o).pkg).or_default();
            *n += 1;
            self.type_gens.insert(o, *n);
        }
    }

    /// Appends the functions that initialise a package to `out`: one for the
    /// variables if necessary, and those called init.
    fn package_init(&mut self, p: &Package, out: &mut Vec<FuncId>) {
        let path = self.c.package(p.id).path.clone();
        let f = self.new_func(&format!("{path}.init"), &format!("{}.init", path_to_prefix(&path)));
        self.enter(f, false);
        for (pos, files) in &p.embeds {
            self.embed(p, *pos, files);
        }
        for i in &p.init_order {
            self.at = i.rhs.pos;
            let lhs: Vec<_> = i.lhs.iter().map(|o| (&*self.c.name(*o) != "_").then(|| self.global(*o))).collect();
            if let [g] = lhs[..] {
                let t = match g {
                    Some(g) => self.p.globals[g as usize].ty,
                    None => {
                        let t = self.c.obj_type(i.lhs[0]);
                        self.to_c(t)
                    }
                };
                self.begin();
                let v = self.expr_as(i.rhs, t);
                let pre = self.finish();
                if let (Some(g), true) = (g, pre.is_empty()) {
                    if let Some(d) = self.static_data(&v) {
                        self.p.globals[g as usize].init = d;
                        continue;
                    }
                }
                for s in pre {
                    self.push(s);
                }
                self.push(Stmt::Assign(g.map(|g| TE::new(t, ExprKind::Global(g))), v));
            } else {
                let vals = self.multi(i.rhs, lhs.len());
                for (g, v) in lhs.into_iter().zip(vals) {
                    if let Some(g) = g {
                        let t = self.p.globals[g as usize].ty;
                        let v = self.convert(v, t);
                        self.push(Stmt::Assign(Some(TE::new(t, ExprKind::Global(g))), v));
                    }
                }
            }
        }
        if !self.fx.last().unwrap().blocks[0].is_empty() {
            out.push(f);
        }
        self.leave();
        self.at = 0;
        for file in &p.files {
            for d in &file.decls {
                if let ast::Decl::Func(d) = d {
                    if d.recv.is_none() && d.name.name == "init" {
                        let o = self.c.info.defs[&d.name.pos];
                        out.push(self.func_instance(o, vec![]));
                    }
                }
            }
        }
    }

    pub(crate) fn global(&mut self, o: ObjId) -> GlobalId {
        if let Some(g) = self.globals.get(&o) {
            return *g;
        }
        let d = self.definition(o);
        if d != o {
            let g = self.global(d);
            self.globals.insert(o, g);
            return g;
        }
        let t = self.c.obj_type(o);
        let ty = self.to_c(t);
        let obj = self.c.obj(o);
        let mut symbol = self.links.names.get(&o).cloned().unwrap_or_else(|| format!("{}.{}", self.c.package(obj.pkg).path, obj.name));
        if &*obj.name == "_" {
            symbol = format!("{symbol}.{}", o.0);
        }
        let g = self.new_global(symbol, ty, Data::Zero);
        self.globals.insert(o, g);
        g
    }
    pub(crate) fn new_global(&mut self, symbol: String, ty: Ty, init: Data) -> GlobalId {
        let foreign = self.links.foreign.contains(&symbol);
        self.p.globals.push(Global { symbol, ty, init, foreign });
        self.p.globals.len() as GlobalId - 1
    }

    // ---- functions

    /// Adds a function. Distinct local types can have the same name, so symbols
    /// may need a number; it does not depend on unrelated functions, because
    /// symbols are part of the cache keys of objects.
    pub(crate) fn new_func(&mut self, symbol: &str, name: &str) -> FuncId {
        let n = self.symbols.entry(symbol.into()).or_default();
        *n += 1;
        let symbol = if *n == 1 { symbol.into() } else { format!("{symbol}#{n}") };
        self.p.funcs.push(Func { symbol, name: name.into(), package: self.package.clone(), ..Func::default() });
        self.p.funcs.len() as FuncId - 1
    }

    /// The function for a declared function or method and its type arguments
    /// (those of the receiver first).
    pub(crate) fn func_instance(&mut self, o: ObjId, targs: Vec<Ty>) -> FuncId {
        let o = self.c.origin(o);
        if let Some(f) = self.instances.get(&(o, targs.clone())) {
            return *f;
        }
        let f = self.make_func_instance(o, targs);
        self.note_keeping(o, f);
        f
    }
    fn make_func_instance(&mut self, o: ObjId, targs: Vec<Ty>) -> FuncId {
        // Functions declared without body are defined elsewhere.
        if self.decls.get(&o).is_some_and(|d| d.0.body.is_none()) {
            if let Some(d) = self.bodyless(o) {
                let f = self.func_instance(d, targs.clone());
                self.instances.insert((o, targs), f);
                return f;
            }
            if let Some(f) = self.links.externals.get(&self.link_symbol(o)).copied() {
                self.instances.insert((o, targs), f);
                return f;
            }
        }
        let sig = self.c.sig(self.c.obj_type(o)).clone();
        let mut symbol = self.link_symbol(o);
        // Where the type arguments of the receiver and of the function go.
        let (of_recv, own) = targs.split_at(sig.rparams.len());
        let list = |v: &[Ty]| v.iter().map(|t| self.p.types.link_name(*t)).collect::<Vec<_>>().join(",");
        if !of_recv.is_empty() {
            let (recv, method) = symbol.rsplit_once('.').expect("a method has a receiver");
            let (recv, paren) = recv.strip_suffix(')').map_or((recv, ""), |r| (r, ")"));
            symbol = format!("{recv}[{}]{paren}.{method}", list(of_recv));
        }
        if !own.is_empty() {
            symbol = format!("{symbol}[{}]", list(own));
        }
        // Names that only generated code and crates/rt use do not show.
        let name = if symbol.starts_with("rt_") { self.symbol(o) } else { symbol.clone() };
        let name = link::RENAMED.iter().find(|r| r.0 == name).map_or(name, |r| r.1.into());
        let path = self.c.package(self.c.obj(o).pkg).path.clone();
        let name = name.strip_prefix(&path).map_or(name.clone(), |n| path_to_prefix(&path) + n);
        let f = self.new_func(&symbol, &name);
        symbol = self.p.funcs[f as usize].symbol.clone();
        if self.decls.get(&o).is_some_and(|d| d.0.body.is_none()) {
            self.links.externals.insert(symbol.clone(), f);
        }
        let tparams: Vec<_> = sig.rparams.iter().chain(sig.tparams.iter()).copied().collect();
        assert_eq!(tparams.len(), targs.len(), "type arguments of {symbol}");
        let env = self.make_env(&tparams, &targs);
        self.instances.insert((o, targs), f);
        self.queue.push((f, o, env));
        f
    }

    fn symbol(&self, o: ObjId) -> String {
        let obj = self.c.obj(o);
        let path = &self.c.package(obj.pkg).path;
        if self.c.is_var(o) {
            return format!("{path}.{}", obj.name);
        }
        let sig = self.c.sig(obj.typ);
        if sig.recv.is_some() {
            let mut t = self.c.skip_alias(self.c.obj_type(sig.recv));
            let mut ptr = false;
            if let t2::Type::Pointer(e) = self.c.ty(t) {
                t = self.c.skip_alias(*e);
                ptr = true;
            }
            if let t2::Type::Named(n) = self.c.ty(t) {
                let name = self.c.name(n.obj);
                let unique = if &*obj.name == "_" { format!(".{}", o.0) } else { String::new() };
                return if ptr { format!("{path}.(*{name}).{}{unique}", obj.name) } else { format!("{path}.{name}.{}{unique}", obj.name) };
            }
        }
        match &*obj.name {
            "init" if self.init_numbers.contains_key(&o) => format!("{path}.init.{}", self.init_numbers[&o]),
            "_" => format!("{path}._.{}", o.0),
            n => format!("{path}.{n}"),
        }
    }

    pub(crate) fn enter(&mut self, id: FuncId, old_loops: bool) {
        self.fx.push(FuncCtx { id, blocks: vec![vec![]], at: 0, range: None, real: self.fx.len(), targets: vec![], labels: HashMap::default(), depth: 0, old_loops });
    }
    pub(crate) fn leave(&mut self) {
        let mut f = self.fx.pop().unwrap();
        assert_eq!(f.blocks.len(), 1);
        self.p.funcs[f.id as usize].body = f.blocks.pop().unwrap();
    }
    pub(crate) fn cur(&self) -> FuncId {
        self.fx.last().unwrap().id
    }

    fn func_body(&mut self, id: FuncId, o: ObjId, env: Rc<Env>) {
        let Some((d, gf)) = self.decls.get(&o).copied() else {
            panic!("no declaration of {}", self.symbol(o));
        };
        let saved = std::mem::replace(&mut self.env, env);
        self.vars.clear();
        self.next_label = 0;
        self.package = self.c.package(self.c.obj(o).pkg).path.clone();
        self.p.funcs[id as usize].package = self.package.clone();
        let targs: Vec<_> = self.env.targs();
        self.place(id, &targs);
        // Its closures belong there, too.
        self.package = self.p.funcs[id as usize].package.clone();
        self.p.funcs[id as usize].pos = d.pos;
        self.p.funcs[id as usize].c_frame = self.links.c_frames.contains(&d.pos);
        self.p.funcs[id as usize].noinline |= self.links.noinline.contains(&d.pos);
        self.p.funcs[id as usize].nosplit = self.links.nosplit.contains(&d.pos);
        self.p.funcs[id as usize].noescape = self.links.noescape.contains(&d.pos);
        self.p.funcs[id as usize].uintptr_escapes = self.links.uintptr_escapes.contains(&d.pos);
        self.p.funcs[id as usize].end = d.body.as_ref().map_or(d.pos, |b| b.end);
        self.at = d.pos;
        self.enter(id, gf.old_loops);
        let sig = self.c.obj_type(o);
        self.signature(d.recv.as_ref(), &d.sig, sig);
        match &d.body {
            Some(b) => self.body(b),
            None => {
                self.p.funcs[id as usize].external = true;
                // Implemented by the runtime library or by an intrinsic?
                let s = self.p.funcs[id as usize].symbol.clone();
                if self.asm.defs.contains(&s) {
                    self.p.funcs[id as usize].external = false;
                    self.abi0_call(id, &s);
                } else if !s.starts_with("rt_") && !self.known.contains(&s) {
                    self.unsupported(d.name.pos, &format!("function {s} is not implemented"));
                }
            }
        }
        self.leave();
        self.at = 0;
        self.env = saved;
    }

    /// The body of a function that assembly implements (design/goasm/03): its arguments go into an area laid out as gc's stack ABI,
    /// ABI0, a thunk calls the assembly with that area as its arguments, and the results come from the area.
    fn abi0_call(&mut self, id: FuncId, symbol: &str) {
        let (params, results) = (self.p.funcs[id as usize].params.clone(), self.p.funcs[id as usize].results.clone());
        let tys = |vs: &[VarId], l: &Lower| -> Vec<Ty> { vs.iter().map(|v| l.p.vars[*v as usize].ty).collect() };
        let (pt, rt) = (tys(&params, self), tys(&results, self));
        let (area_ty, size) = self.abi0_area(&pt, &rt);
        let first = pt.len() + 1;
        let area = self.new_var("area", area_ty);
        self.push(Stmt::Declare(area, TE::zero(area_ty)));
        for (i, v) in params.iter().enumerate() {
            let (a, x) = (self.var(area), self.var(*v));
            let place = TE::new(x.ty, ExprKind::Field(Box::new(a), i));
            self.push(Stmt::Assign(Some(place), x));
        }
        // The thunk: one parameter, the area; it does not keep it.
        let thunk = self.new_func(&format!("{symbol}.abi0call"), &format!("{symbol}.abi0call"));
        let ptr = Basic::UnsafePointer.ty();
        self.p.vars.push(Var { name: "area".into(), ty: ptr, owner: thunk, addr_taken: false, captured: false, reassigned: false, changed: false, heap: false });
        self.var_depths.push(0);
        let t = &mut self.p.funcs[thunk as usize];
        t.params = vec![self.p.vars.len() as VarId - 1];
        (t.external, t.noescape, t.nosplit, t.abi0) = (true, true, true, Some((format!("{symbol}.abi0"), size)));
        self.p.vars[area as usize].addr_taken = true;
        let a = self.var(area);
        let addr = TE::new(self.p.types.ptr(area_ty), ExprKind::Addr(Box::new(a)));
        let arg = TE::new(ptr, ExprKind::Convert(Box::new(addr)));
        self.push(Stmt::Call { dsts: vec![], callee: Callee::Static(thunk), args: vec![arg], link: Link::Known });
        for (j, v) in results.iter().enumerate() {
            let a = self.var(area);
            let ty = self.p.vars[*v as usize].ty;
            let value = TE::new(ty, ExprKind::Field(Box::new(a), first + j));
            let place = self.var(*v);
            self.push(Stmt::Assign(Some(place), value));
        }
        self.push(Stmt::Return);
    }

    /// What assembly refers to in Go: functions get an ABI0 entry, whose body is made here; variables are noted, since assembly may
    /// write them (design/goasm/03, 04).
    fn asm_references(&mut self, packages: &[Package]) {
        for r in &self.asm.refs {
            let Some((pkg, name)) = r.rsplit_once('.') else { continue };
            let Some(p) = packages.iter().find(|p| self.c.package(p.id).path == pkg || pkg == "main" && self.c.package(p.id).name.as_str() == "main") else { continue };
            let scope = self.c.package(p.id).scope;
            let o = self.c.scope_lookup(scope, name);
            if o == ObjId::default() || self.asm.defs.contains(r) {
                continue;
            }
            match self.c.obj(o).kind {
                t2::ObjKind::Var { .. } => {
                    let g = self.global(o);
                    self.p.asm_globals.push(g);
                }
                t2::ObjKind::Func { .. } if self.c.sig(self.c.obj_type(o)).tparams.is_empty() => {
                    let f = self.func_instance(o, vec![]);
                    self.abi0_entry(f, o, r);
                }
                _ => {}
            }
        }
    }

    /// `go_asm.h` for the packages with assembly: integer, boolean and string constants, sizes and field offsets of struct types
    /// declared in the package. Oracle: dumpasmhdr in cmd/compile/internal/gc/export.go.
    fn asm_headers(&mut self, packages: &[Package]) {
        for p in packages {
            let pkg = self.c.package(p.id);
            let path = if pkg.name.to_string() == "main" { "main".to_string() } else { pkg.path.to_string() };
            if !self.asm.packages.contains(&path) {
                continue;
            }
            let mut text = format!("// generated by dyigo, as compile -asmhdr, from package {}\n\n", pkg.name);
            let scope = pkg.scope;
            let elems: Vec<(String, ObjId)> = self.c.scope(scope).elems.iter().map(|(n, o)| (n.to_string(), *o)).collect();
            for (name, o) in elems {
                if name == "_" {
                    continue;
                }
                match &self.c.obj(o).kind {
                    t2::ObjKind::Const { val: Some(v) } => {
                        if !matches!(v.kind(), t2::constant::Kind::Float | t2::constant::Kind::Complex | t2::constant::Kind::Unknown) {
                            text += &format!("#define const_{name} {}\n", v.exact_string());
                        }
                    }
                    t2::ObjKind::TypeName => {
                        let t = self.c.obj_type(o);
                        if let t2::Type::Named(n) = self.c.ty(t) {
                            if !n.tparams.is_empty() {
                                continue;
                            }
                        }
                        let ct = self.to_c(t);
                        let Kind::Struct(fields) = self.p.types.ukind(ct).clone() else { continue };
                        let (offs, size, _) = self.p.types.struct_layout(ct);
                        text += &format!("#define {name}__size {size}\n");
                        for (f, off) in fields.iter().zip(offs) {
                            let short = f.name.rsplit('.').next().unwrap_or(&f.name);
                            if short != "_" {
                                text += &format!("#define {name}_{short} {off}\n");
                            }
                        }
                    }
                    _ => {}
                }
            }
            self.p.asm_headers.push((path, text));
        }
    }

    /// The body of the ABI0 entry of `f`: it reads the arguments from the caller's area, calls `f` and writes the results back.
    fn abi0_entry(&mut self, f: FuncId, o: ObjId, symbol: &str) {
        // From the signature: the function's own variables come with its body, later.
        let sig = self.c.sig(self.c.obj_type(o)).clone();
        let pt: Vec<Ty> = sig.params.iter().map(|p| { let t = self.c.obj_type(*p); self.to_c(t) }).collect();
        let rt: Vec<Ty> = sig.results.iter().map(|p| { let t = self.c.obj_type(*p); self.to_c(t) }).collect();
        let area_ty = self.abi0_area(&pt, &rt).0;
        let id = self.new_func(&format!("{symbol}.abi0body"), &format!("{symbol}.abi0body"));
        self.p.funcs[id as usize].abi0_entry = Some(format!("{symbol}.abi0"));
        self.p.funcs[id as usize].noinline = true;
        // Only assembly calls it.
        self.p.called.push(id);
        self.enter(id, false);
        // The area's own pointer type, so that analyses see the writes through it.
        let pty = self.p.types.ptr(area_ty);
        let area = self.new_var("area", pty);
        self.p.funcs[id as usize].params = vec![area];
        let p = self.var(area);
        let field = |_: &mut Lower, i: usize, t: Ty| TE::new(t, ExprKind::Field(Box::new(TE::new(area_ty, ExprKind::Deref(Box::new(p.clone())))), i));
        let args: Vec<TE> = pt.iter().enumerate().map(|(i, t)| field(self, i, *t)).collect();
        let dsts: Vec<VarId> = rt.iter().map(|t| self.dst(*t)).collect();
        self.push(Stmt::Call { dsts: dsts.iter().map(|d| Some(*d)).collect(), callee: Callee::Static(f), args, link: Link::Known });
        for (j, d) in dsts.iter().enumerate() {
            let place = field(self, pt.len() + 1 + j, rt[j]);
            let v = self.var(*d);
            self.push(Stmt::Assign(Some(place), v));
        }
        self.push(Stmt::Return);
        self.leave();
    }

    /// The type of an ABI0 argument area for parameters `pt` and results `rt`, laid out as gc's stack ABI: fields p0.., a field of
    /// [0]uint64 that aligns the results to 8, r0..; and the size of the area.
    fn abi0_area(&mut self, pt: &[Ty], rt: &[Ty]) -> (Ty, u64) {
        let types = &mut self.p.types;
        let align8 = types.mk(Kind::Array(0, Basic::Uint64.ty()));
        let field = |name: String, ty| Field { name, ty, embedded: false, tag: String::new() };
        let mut fields: Vec<Field> = pt.iter().enumerate().map(|(i, t)| field(format!("p{i}"), *t)).collect();
        fields.push(field("_".into(), align8));
        fields.extend(rt.iter().enumerate().map(|(i, t)| field(format!("r{i}"), *t)));
        let t = types.mk(Kind::Struct(fields.clone()));
        let (offs, _, _) = types.struct_layout(t);
        let end = fields.iter().zip(&offs).map(|(f, o)| o + types.size_align(f.ty).0).max().unwrap_or(0);
        (t, end.next_multiple_of(8))
    }

    /// Creates the parameter and result variables of the current function.
    pub(crate) fn signature(&mut self, recv: Option<&ast::Param>, ft: &FuncType, sig: t2::Ty) {
        let s = self.c.sig(sig).clone();
        let f = self.cur() as usize;
        let names = recv.into_iter().chain(&ft.params).map(|p| p.name.as_ref());
        let objs = s.recv.is_some().then_some(s.recv).into_iter().chain(s.params.iter().copied());
        for (n, o) in names.zip(objs) {
            let v = self.param(n, o);
            self.p.funcs[f].params.push(v);
        }
        for (r, o) in ft.results.iter().zip(s.results.iter()) {
            let v = self.param(r.name.as_ref(), *o);
            self.p.funcs[f].results.push(v);
        }
    }
    fn param(&mut self, name: Option<&ast::Ident>, o: ObjId) -> VarId {
        let t = self.c.obj_type(o);
        let t = self.to_c(t);
        let v = self.new_var(name.map_or("", |n| &n.name), t);
        // The body refers to the object recorded at the declaration.
        let o = name.and_then(|n| self.c.info.defs.get(&n.pos)).copied().unwrap_or(o);
        self.vars.insert(o, v);
        v
    }
    /// Lowers the statements of a function and the implicit return.
    pub(crate) fn body(&mut self, b: &'static ast::Block) {
        self.collect_labels(&b.stmts);
        self.stmts(&b.stmts);
        self.at = b.end;
        if self.p.funcs[self.cur() as usize].results.is_empty() {
            self.push(Stmt::Return);
        }
    }

    // ---- statements under construction

    pub(crate) fn push(&mut self, s: Stmt) {
        let at = self.at;
        let f = self.fx.last_mut().unwrap();
        let b = f.blocks.last_mut().unwrap();
        if f.at != at && at != 0 {
            b.push(Stmt::At(at));
            f.at = at;
        }
        b.push(s);
    }
    /// Starts a nested statement list, ended by `finish`.
    pub(crate) fn begin(&mut self) {
        let f = self.fx.last_mut().unwrap();
        f.blocks.push(vec![]);
        f.at = 0;
    }
    pub(crate) fn finish(&mut self) -> Vec<Stmt> {
        let f = self.fx.last_mut().unwrap();
        f.at = 0;
        f.blocks.pop().unwrap()
    }
    pub(crate) fn new_label(&mut self) -> LabelId {
        self.next_label += 1;
        self.next_label
    }

    // ---- variables

    pub(crate) fn new_var(&mut self, name: &str, ty: Ty) -> VarId {
        let owner = self.cur();
        self.p.vars.push(Var { name: name.into(), ty, owner, addr_taken: false, captured: false, reassigned: false, changed: false, heap: false });
        self.var_depths.push(self.fx.last().map_or(0, |f| f.depth));
        self.p.vars.len() as VarId - 1
    }
    /// A reference to a variable, capturing it if it belongs to an enclosing function.
    pub(crate) fn var(&mut self, v: VarId) -> TE {
        let owner = self.p.vars[v as usize].owner;
        if owner != self.cur() && !self.p.vars[v as usize].captured {
            // Assignments before the first capture do not matter, unless the code can run again.
            // Oracle: OCLOSURE in cmd/compile/internal/escape/expr.go, flowClosure.
            if let Some(f) = self.fx.iter().find(|f| f.id == owner) {
                let x = &mut self.p.vars[v as usize];
                x.changed &= f.depth != self.var_depths[v as usize] || !f.labels.is_empty();
                x.changed |= self.p.types.size_align(x.ty).0 > 128;
            }
        }
        for f in self.fx.iter().rev().take_while(|f| f.id != owner) {
            self.p.vars[v as usize].captured = true;
            let caps = &mut self.p.funcs[f.id as usize].captures;
            if !caps.contains(&v) {
                caps.push(v);
            }
        }
        TE::new(self.p.vars[v as usize].ty, ExprKind::Var(v))
    }
    pub(crate) fn reassigned(&mut self, v: VarId) {
        self.p.vars[v as usize].reassigned = true;
        self.p.vars[v as usize].changed = true;
    }
    pub(crate) fn set_var(&mut self, v: VarId, e: TE) {
        let place = self.var(v);
        self.reassigned(v);
        self.push(Stmt::Assign(Some(place), e));
    }
    /// A temporary that a single statement writes as its destination.
    pub(crate) fn dst(&mut self, ty: Ty) -> VarId {
        self.new_var(".t", ty)
    }
    /// Evaluates `e` now; the result can be used any number of times later.
    pub(crate) fn temp(&mut self, e: TE) -> TE {
        if e.is_const() {
            return e;
        }
        // A temporary that nothing changes is stable already.
        if let ExprKind::Var(v) = e.kind {
            let x = &self.p.vars[v as usize];
            if x.name == ".t" && !x.reassigned {
                return e;
            }
        }
        let v = self.new_var(".t", e.ty);
        self.push(Stmt::Declare(v, e));
        self.var(v)
    }

    /// Records that the address of a place is taken.
    pub(crate) fn addr_of(&mut self, place: TE) -> TE {
        let mut p = &place;
        loop {
            match &p.kind {
                ExprKind::Var(v) => {
                    self.p.vars[*v as usize].addr_taken = true;
                    break;
                }
                ExprKind::Field(x, _) => p = x,
                ExprKind::Index(x, _) if matches!(self.p.types.ukind(x.ty), Kind::Array(..)) => p = x,
                ExprKind::Deref(x) => {
                    if let (ExprKind::Addr(_), true) = (&x.kind, std::ptr::eq(p, &place)) {
                        return (**x).clone();
                    }
                    break;
                }
                _ => break,
            }
        }
        let t = self.p.types.ptr(place.ty);
        TE::new(t, ExprKind::Addr(Box::new(place)))
    }

    // ---- facts recorded by the checker

    pub(crate) fn tv(&self, e: t2::E) -> &Tv {
        self.c.info.types.get(&e.id).unwrap_or_else(|| {
            panic!("no type recorded for {:?} at {}", e.kind, self.c.source.borrow().position(e.pos))
        })
    }
    /// The concrete type of an expression. Untyped values get their default type.
    pub(crate) fn type_of(&mut self, e: t2::E) -> Ty {
        let t = self.tv(e).typ;
        self.to_c(t)
    }
    pub(crate) fn is_nil(&self, e: t2::E) -> bool {
        self.tv(e).mode == t2::Mode::NilValue
    }
    pub(crate) fn is_type(&self, e: t2::E) -> bool {
        self.tv(e).mode == t2::Mode::TypExpr
    }
    /// The object an identifier or qualified identifier refers to.
    pub(crate) fn object(&self, e: t2::E) -> Option<ObjId> {
        match &e.kind {
            ast::ExprKind::Paren(x) => self.object(x),
            ast::ExprKind::Ident(_) => self.c.info.uses.get(&e.pos).copied(),
            ast::ExprKind::Selector(_, s) if !self.c.info.selections.contains_key(&e.id) => self.c.info.uses.get(&s.pos).copied(),
            _ => None,
        }
    }
    pub(crate) fn builtin_of(&self, e: t2::E) -> Option<t2::BuiltinId> {
        match self.c.obj(self.object(e)?).kind {
            ObjKind::Builtin(b) => Some(b),
            _ => None,
        }
    }
}

/// The form of an import path in symbols. Oracle: cmd/internal/objabi.PathToPrefix.
fn path_to_prefix(path: &str) -> String {
    let slash = path.rfind('/').map_or(0, |i| i + 1);
    let mut out = String::new();
    for (i, c) in path.bytes().enumerate() {
        if c <= b' ' || (c == b'.' && i >= slash) || matches!(c, b'%' | b'"') || c >= 0x7f {
            out += &format!("%{c:02x}");
        } else {
            out.push(c as char);
        }
    }
    out
}
