//! Package-level checking: object collection, type expressions, lookup.

use crate::constant::Const;
use crate::types::*;
use dyigo_syntax::{ast::*, Error, Pos};
use std::collections::{HashMap, HashSet};

pub type ObjId = u32;
pub type R<T> = Result<T, Error>;

pub fn err<T>(pos: Pos, msg: impl Into<String>) -> R<T> {
    Err(Error { pos, msg: msg.into() })
}
pub fn unsupported<T>(pos: Pos, what: &str) -> R<T> {
    err(pos, format!("unsupported: {what}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    Append, Cap, Clear, Close, Copy, Delete, Len, Make, Max, Min, New, Panic, Print, Println, Recover,
}

#[derive(Clone, Debug)]
pub enum ObjKind {
    Const(Const),
    Type,
    /// `escapes`: captured by a closure or address taken, hence heap allocated.
    Var { global: bool, func: u32, escapes: bool, used: bool },
    /// Index into `Info::funcs`.
    Func(u32),
    Builtin(Builtin),
    Nil,
}

#[derive(Clone, Debug)]
pub struct Obj {
    pub name: String,
    pub kind: ObjKind,
    pub ty: Ty,
    pub pos: Pos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    NoValue, Type, Builtin(Builtin), Const, Value,
    /// Addressable.
    Var,
    MapIndex,
    /// A value that also has a comma-ok form.
    CommaOk,
    Nil,
}

#[derive(Clone, Debug)]
pub struct TV {
    pub mode: Mode,
    pub ty: Ty,
    pub val: Option<Const>,
}

#[derive(Clone, Debug)]
pub enum SelKind {
    Field,
    /// Statically resolved method; the object is a `Func`.
    Method { obj: ObjId, ptr_recv: bool },
    Interface { index: usize },
    /// `T.Method`
    MethodExpr { name: String },
}

/// `path` lists field indices; pointers are dereferenced implicitly along the way.
#[derive(Clone, Debug)]
pub struct Selection {
    pub path: Vec<usize>,
    pub kind: SelKind,
}

/// One function or method declaration.
#[derive(Clone)]
pub struct FuncInfo {
    pub decl: std::rc::Rc<FuncDecl>,
    pub symbol: String,
    /// Receiver type, if a method.
    pub recv: Option<Ty>,
    pub sig: Ty,
}

pub struct InitStep {
    pub lhs: Vec<Option<ObjId>>,
    pub rhs: Expr,
}

#[derive(Default)]
pub struct Info {
    pub types: Types,
    pub objs: Vec<Obj>,
    pub tv: HashMap<ExprId, TV>,
    pub uses: HashMap<ExprId, ObjId>,
    /// Defining identifiers by position. For a type switch, the position of the
    /// clause maps to the variable implicitly declared in it.
    pub defs: HashMap<Pos, ObjId>,
    pub selections: HashMap<ExprId, Selection>,
    pub funcs: Vec<FuncInfo>,
    pub init: Vec<InitStep>,
    pub inits: Vec<u32>,
    pub globals: Vec<ObjId>,
    /// Function literals and declarations (by position) that call `recover`.
    pub recovers: HashSet<Pos>,
    /// Functions (by position) that contain a `defer` statement.
    pub defers: HashSet<Pos>,
}

pub(crate) enum PkgDecl {
    Const(ValueSpec, usize),
    Var(std::rc::Rc<ValueSpec>, usize),
    Type(TypeSpec),
}

pub(crate) struct FuncCtx {
    pub results: Vec<Ty>,
    pub named_results: bool,
    pub pos: Pos,
}

pub struct Checker {
    pub info: Info,
    pub(crate) scopes: Vec<HashMap<String, ObjId>>,
    pub(crate) pending: HashMap<String, PkgDecl>,
    resolving: Vec<String>,
    pub(crate) iota: Option<u32>,
    pub(crate) func: Vec<FuncCtx>,
    /// Package-level objects referenced by the declaration being checked.
    pub(crate) deps: HashSet<ObjId>,
    func_deps: HashMap<ObjId, HashSet<ObjId>>,
    local_types: u32,
    pub(crate) pkg: String,
}

pub fn check_package(files: &[File]) -> R<Info> {
    let mut c = Checker {
        info: Info::default(), scopes: vec![HashMap::new()], pending: HashMap::new(), resolving: vec![],
        iota: None, func: vec![], deps: HashSet::new(), func_deps: HashMap::new(), local_types: 0,
        pkg: files[0].package.name.clone(),
    };
    c.universe();
    c.package(files)?;
    Ok(c.info)
}

impl Checker {
    fn universe(&mut self) {
        let mut add = |name: &str, kind, ty| {
            let id = self.info.objs.len() as ObjId;
            self.info.objs.push(Obj { name: name.into(), kind, ty, pos: 0 });
            self.scopes[0].insert(name.into(), id);
        };
        use Basic::*;
        for (n, b) in [
            ("bool", Bool), ("int", Int), ("int8", Int8), ("int16", Int16), ("int32", Int32), ("int64", Int64),
            ("uint", Uint), ("uint8", Uint8), ("uint16", Uint16), ("uint32", Uint32), ("uint64", Uint64),
            ("uintptr", Uintptr), ("float32", Float32), ("float64", Float64), ("string", String), ("byte", Uint8),
            ("rune", Int32),
        ] {
            add(n, ObjKind::Type, b.ty());
        }
        add("any", ObjKind::Type, ANY);
        add("error", ObjKind::Type, ERROR);
        add("true", ObjKind::Const(Const::Bool(true)), UntypedBool.ty());
        add("false", ObjKind::Const(Const::Bool(false)), UntypedBool.ty());
        add("iota", ObjKind::Const(Const::int(0)), UntypedInt.ty());
        add("nil", ObjKind::Nil, UntypedNil.ty());
        use Builtin as B;
        for (n, b) in [
            ("append", B::Append), ("cap", B::Cap), ("clear", B::Clear), ("close", B::Close), ("copy", B::Copy),
            ("delete", B::Delete), ("len", B::Len), ("make", B::Make), ("max", B::Max), ("min", B::Min),
            ("new", B::New), ("panic", B::Panic), ("print", B::Print), ("println", B::Println), ("recover", B::Recover),
        ] {
            add(n, ObjKind::Builtin(b), INVALID);
        }
    }

    pub(crate) fn declare(&mut self, id: &Ident, kind: ObjKind, ty: Ty) -> R<ObjId> {
        let oid = self.new_obj(id, kind, ty);
        if id.name != "_" {
            if let Some(old) = self.scopes.last_mut().unwrap().insert(id.name.clone(), oid) {
                let _ = old;
                return err(id.pos, format!("{} redeclared in this block", id.name));
            }
        }
        Ok(oid)
    }
    pub(crate) fn new_obj(&mut self, id: &Ident, kind: ObjKind, ty: Ty) -> ObjId {
        let oid = self.info.objs.len() as ObjId;
        self.info.objs.push(Obj { name: id.name.clone(), kind, ty, pos: id.pos });
        self.info.defs.insert(id.pos, oid);
        oid
    }
    pub(crate) fn local_var(&self) -> ObjKind {
        ObjKind::Var { global: false, func: self.func.len() as u32, escapes: false, used: false }
    }

    fn package(&mut self, files: &[File]) -> R<()> {
        self.scopes.push(HashMap::new());
        let mut order = vec![];
        let mut funcs = vec![];
        let mut taken: HashSet<String> = HashSet::new();
        let mut vars = vec![];
        for f in files {
            if let Some(i) = f.imports.first() {
                return unsupported(i.pos, &format!("import {:?}", i.path));
            }
            for d in &f.decls {
                match d {
                    Decl::Func(d) => {
                        if d.recv.is_none() && d.name.name != "init" && d.name.name != "_" && !taken.insert(d.name.name.clone()) {
                            return err(d.name.pos, format!("{} redeclared in this block", d.name.name));
                        }
                        funcs.push(std::rc::Rc::new((**d).clone()));
                    }
                    Decl::Type(t) => {
                        self.add_pending(&t.name, PkgDecl::Type(t.clone()), &mut taken, &mut order)?;
                    }
                    Decl::Const(s) => {
                        for (i, n) in s.names.iter().enumerate() {
                            self.add_pending(n, PkgDecl::Const(s.clone(), i), &mut taken, &mut order)?;
                        }
                    }
                    Decl::Var(s) => {
                        let s = std::rc::Rc::new(s.clone());
                        vars.push(s.clone());
                        for (i, n) in s.names.iter().enumerate() {
                            if n.name != "_" {
                                self.add_pending(n, PkgDecl::Var(s.clone(), i), &mut taken, &mut order)?;
                            }
                        }
                    }
                }
            }
        }
        // Functions are declared first (signatures need types, which resolve on demand).
        let mut bodies = vec![];
        let mut plain = vec![];
        for d in &funcs {
            if !d.tparams.is_empty() {
                return unsupported(d.pos, "type parameters");
            }
            if d.recv.is_none() && d.name.name != "init" && d.name.name != "_" {
                let idx = self.info.funcs.len() as u32;
                self.info.funcs.push(FuncInfo { decl: d.clone(), symbol: format!("{}.{}", self.pkg, d.name.name), recv: None, sig: INVALID });
                let o = self.new_obj(&d.name, ObjKind::Func(idx), INVALID);
                self.scopes[1].insert(d.name.name.clone(), o);
                plain.push((o, idx));
            }
        }
        for name in &order {
            self.resolve(name, 0)?;
        }
        // Bare methods must exist before any body is checked.
        for d in &funcs {
            if d.recv.is_some() {
                let o = self.declare_method(d)?;
                bodies.push(o);
            } else if d.name.name == "init" || d.name.name == "_" {
                let idx = self.info.funcs.len() as u32;
                let sig = self.sig(&d.sig)?;
                self.info.funcs.push(FuncInfo { decl: d.clone(), symbol: format!("{}.{}.{idx}", self.pkg, d.name.name), recv: None, sig });
                let o = self.new_obj(&d.name, ObjKind::Func(idx), sig);
                if d.name.name == "init" {
                    self.info.inits.push(idx);
                }
                bodies.push(o);
            }
        }
        for (o, idx) in plain {
            let d = self.info.funcs[idx as usize].decl.clone();
            let sig = self.sig(&d.sig)?;
            self.info.funcs[idx as usize].sig = sig;
            self.info.objs[o as usize].ty = sig;
            bodies.push(o);
        }
        // Variables without an explicit type need function signatures.
        let mut var_steps = vec![];
        for s in &vars {
            for n in &s.names {
                if n.name != "_" {
                    self.resolve(&n.name, n.pos)?;
                }
            }
            self.check_global_var(s, &mut var_steps)?;
        }
        for o in bodies {
            let ObjKind::Func(idx) = self.info.objs[o as usize].kind else { unreachable!() };
            self.deps.clear();
            self.func_body_of(idx)?;
            let deps = std::mem::take(&mut self.deps);
            self.func_deps.insert(o, deps);
        }
        self.init_order(var_steps)?;
        if self.pkg == "main" && !self.scopes[1].contains_key("main") {
            return err(files[0].pos, "function main is undeclared in the main package");
        }
        Ok(())
    }

    fn add_pending(&mut self, n: &Ident, d: PkgDecl, taken: &mut HashSet<String>, order: &mut Vec<String>) -> R<()> {
        let key = if n.name == "_" { format!("_{}", n.pos) } else { n.name.clone() };
        if n.name != "_" && !taken.insert(n.name.clone()) {
            return err(n.pos, format!("{} redeclared in this block", n.name));
        }
        if !matches!(d, PkgDecl::Var(..)) {
            order.push(key.clone());
        }
        self.pending.insert(key, d);
        Ok(())
    }

    fn func_body_of(&mut self, idx: u32) -> R<()> {
        let f = self.info.funcs[idx as usize].clone();
        let Some(body) = &f.decl.body else {
            return err(f.decl.name.pos, "missing function body");
        };
        self.func_body(f.decl.recv.as_ref().map(|r| (r, f.recv.unwrap())), &f.decl.sig, f.sig, body, f.decl.pos)
    }

    fn declare_method(&mut self, d: &std::rc::Rc<FuncDecl>) -> R<ObjId> {
        let recv = d.recv.as_ref().unwrap();
        let rt = self.ty(&recv.ty)?;
        let (base, ptr_recv) = match self.info.types.kind(rt) {
            Kind::Pointer(e) => (*e, true),
            _ => (rt, false),
        };
        let Kind::Named(n) = *self.info.types.kind(base) else {
            return err(recv.ty.pos, format!("invalid receiver type {}", self.info.types.name(rt)));
        };
        if base == ERROR {
            return err(recv.ty.pos, "cannot define new methods on non-local type error");
        }
        if matches!(self.info.types.ukind(base), Kind::Pointer(_) | Kind::Interface(_)) {
            return err(recv.ty.pos, format!("invalid receiver type {} (pointer or interface type)", self.info.types.name(base)));
        }
        let sig = self.sig(&d.sig)?;
        let idx = self.info.funcs.len() as u32;
        let tname = self.info.types.named[n as usize].name.clone();
        let mname = d.name.name.clone();
        let symbol = if ptr_recv {
            format!("{}.(*{}).{mname}", self.pkg, tname.rsplit('.').next().unwrap())
        } else {
            format!("{tname}.{mname}")
        };
        let symbol = if mname == "_" { format!("{symbol}.{idx}") } else { symbol };
        self.info.funcs.push(FuncInfo { decl: d.clone(), symbol, recv: Some(rt), sig });
        let obj = self.new_obj(&d.name, ObjKind::Func(idx), sig);
        if mname != "_" {
            if self.info.types.named[n as usize].methods.iter().any(|m| m.name == mname) {
                return err(d.name.pos, format!("method {}.{mname} already declared", tname.rsplit('.').next().unwrap()));
            }
            if let Kind::Struct(f) = self.info.types.ukind(base) {
                if f.iter().any(|f| f.name == mname) {
                    return err(d.name.pos, format!("field and method with the same name {mname}"));
                }
            }
            self.info.types.named[n as usize].methods.push(MethodDecl { name: mname, ptr_recv, sig, obj });
        }
        Ok(obj)
    }

    // ---- resolution of package-level declarations

    /// Finds `name`, resolving its package-level declaration if necessary.
    pub(crate) fn lookup(&mut self, name: &str, pos: Pos) -> R<ObjId> {
        for i in (0..self.scopes.len()).rev() {
            if let Some(o) = self.scopes[i].get(name) {
                return Ok(*o);
            }
            if i == 1 && self.pending.contains_key(name) {
                self.resolve(name, pos)?;
                return Ok(self.scopes[1][name]);
            }
        }
        if matches!(name, "complex" | "complex64" | "complex128" | "real" | "imag") {
            return unsupported(pos, "complex numbers");
        }
        err(pos, format!("undefined: {name}"))
    }

    fn resolve(&mut self, name: &str, pos: Pos) -> R<()> {
        if self.resolving.iter().any(|n| n == name) {
            return err(pos, format!("initialization cycle or invalid recursive reference to {name}"));
        }
        let Some(d) = self.pending.remove(name) else { return Ok(()) };
        // Package-level declarations are checked outside the current function.
        let scopes = self.scopes.split_off(2);
        let func = std::mem::take(&mut self.func);
        let iota = self.iota.take();
        let deps = std::mem::take(&mut self.deps);
        self.resolving.push(name.into());
        let r = match d {
            PkgDecl::Type(t) => self.type_decl(&t),
            PkgDecl::Const(s, i) => self.const_decl(&s, i),
            PkgDecl::Var(s, i) => self.global_var(&s, i),
        };
        self.resolving.pop();
        self.deps = deps;
        self.iota = iota;
        self.func = func;
        self.scopes.extend(scopes);
        r
    }

    pub(crate) fn type_decl(&mut self, t: &TypeSpec) -> R<()> {
        if !t.tparams.is_empty() {
            return unsupported(t.name.pos, "type parameters");
        }
        if t.alias {
            let ty = self.ty(&t.ty)?;
            self.declare(&t.name, ObjKind::Type, ty)?;
            return Ok(());
        }
        let name = format!("{}.{}", self.pkg, t.name.name);
        if !self.func.is_empty() {
            self.local_types += 1;
        }
        let ty = self.info.types.new_named(name);
        // Visible inside its own definition.
        self.declare(&t.name, ObjKind::Type, ty)?;
        let rhs = self.ty(&t.ty)?;
        // `rhs` may be a named type still being declared. The chain is then
        // followed by `Types::under`, so it must not lead back here.
        let mut r = rhs;
        while let Kind::Named(n) = self.info.types.kind(r) {
            if r == ty {
                return err(t.name.pos, format!("invalid recursive type {}", t.name.name));
            }
            r = self.info.types.named[*n as usize].underlying;
        }
        let under = if r == INVALID { rhs } else { r };
        let Kind::Named(n) = *self.info.types.kind(ty) else { unreachable!() };
        self.info.types.named[n as usize].underlying = under;
        if self.contains_by_value(under, ty, 0) {
            return err(t.name.pos, format!("invalid recursive type {}", t.name.name));
        }
        Ok(())
    }

    fn contains_by_value(&self, t: Ty, target: Ty, depth: u32) -> bool {
        if t == target || depth > 100 {
            return true;
        }
        let t = match self.info.types.kind(t) {
            Kind::Named(_) => self.info.types.under(t),
            _ => t,
        };
        match self.info.types.kind(t) {
            Kind::Array(_, e) => self.contains_by_value(*e, target, depth + 1),
            Kind::Struct(f) => f.iter().any(|f| self.contains_by_value(f.ty, target, depth + 1)),
            _ => false,
        }
    }

    pub(crate) fn const_decl(&mut self, s: &ValueSpec, i: usize) -> R<()> {
        let name = &s.names[i];
        let Some(x) = s.values.get(i) else {
            return err(name.pos, "missing init expr for const declaration");
        };
        if s.values.len() > s.names.len() && i + 1 == s.names.len() {
            return err(s.values[s.names.len()].pos, "extra init expr");
        }
        let old = self.iota.replace(s.iota);
        let mut op = self.expr(x)?;
        if op.mode != Mode::Const {
            return err(x.pos, format!("{} is not constant", self.describe(x, &op)));
        }
        if let Some(t) = &s.ty {
            let t = self.ty(t)?;
            self.assign(&mut op, x, t, "constant declaration")?;
        }
        self.iota = old;
        self.declare(name, ObjKind::Const(op.val.clone().unwrap()), op.ty)?;
        Ok(())
    }

    fn global_var(&mut self, s: &ValueSpec, i: usize) -> R<()> {
        // The initialiser is checked again in `check_global_var` to collect
        // dependencies; here only the type matters.
        let ty = match &s.ty {
            Some(t) => self.ty(t)?,
            None if s.values.len() == 1 && s.names.len() > 1 => {
                let op = self.expr_multi(&s.values[0], s.names.len())?;
                match op.len() {
                    n if n == s.names.len() => op[i],
                    n => return err(s.pos, format!("assignment mismatch: {} variables but {} values", s.names.len(), n)),
                }
            }
            None => {
                let Some(x) = s.values.get(i) else {
                    return err(s.pos, format!("assignment mismatch: {} variables but {} values", s.names.len(), s.values.len()));
                };
                // Functions may not have a signature yet if reached from a type.
                let op = self.expr(x)?;
                self.var_type(x, &op)?
            }
        };
        let kind = ObjKind::Var { global: true, func: 0, escapes: false, used: true };
        let o = self.declare(&s.names[i], kind, ty)?;
        self.info.globals.push(o);
        Ok(())
    }

    /// The type of a variable initialised with `op`.
    pub(crate) fn var_type(&mut self, x: &Expr, op: &TV) -> R<Ty> {
        match op.mode {
            Mode::Nil => err(x.pos, "use of untyped nil in variable declaration"),
            Mode::NoValue => err(x.pos, "expression (no value) used as value"),
            Mode::Type | Mode::Builtin(_) => err(x.pos, format!("{} is not an expression", self.describe(x, op))),
            _ => {
                let t = self.info.types.default_type(op.ty);
                if let Kind::Tuple(v) = self.info.types.kind(t) {
                    return err(x.pos, format!("assignment mismatch: 1 variable but expression returns {} values", v.len()));
                }
                Ok(t)
            }
        }
    }

    fn check_global_var(&mut self, s: &ValueSpec, steps: &mut Vec<(InitStep, HashSet<ObjId>)>) -> R<()> {
        let ids: Vec<Option<ObjId>> =
            s.names.iter().map(|n| (n.name != "_").then(|| self.scopes[1][&n.name])).collect();
        let declared = match &s.ty {
            Some(t) => Some(self.ty(t)?),
            None => None,
        };
        if s.values.is_empty() {
            return Ok(());
        }
        if s.values.len() == 1 && s.names.len() > 1 {
            self.deps.clear();
            let tys = self.expr_multi(&s.values[0], s.names.len())?;
            if tys.len() != ids.len() {
                return err(s.pos, format!("assignment mismatch: {} variables but {} values", ids.len(), tys.len()));
            }
            for (id, t) in ids.iter().zip(&tys) {
                if let Some(target) = id.map(|i| self.info.objs[i as usize].ty).or(declared) {
                    self.check_assignable(*t, target, s.values[0].pos, "variable declaration")?;
                }
            }
            steps.push((InitStep { lhs: ids, rhs: s.values[0].clone() }, std::mem::take(&mut self.deps)));
            return Ok(());
        }
        if s.values.len() != s.names.len() {
            return err(s.pos, format!("assignment mismatch: {} variables but {} values", s.names.len(), s.values.len()));
        }
        for (id, x) in ids.into_iter().zip(&s.values) {
            self.deps.clear();
            let mut op = self.expr(x)?;
            let t = match id.map(|i| self.info.objs[i as usize].ty).or(declared) {
                Some(t) => t,
                None => self.var_type(x, &op)?,
            };
            self.assign(&mut op, x, t, "variable declaration")?;
            steps.push((InitStep { lhs: vec![id], rhs: x.clone() }, std::mem::take(&mut self.deps)));
        }
        Ok(())
    }

    /// Orders variable initialisation as types2/initorder.go does: repeatedly
    /// take the variable with the fewest open dependencies, then the earliest.
    /// Variables without initialiser count as dependencies too.
    fn init_order(&mut self, steps: Vec<(InitStep, HashSet<ObjId>)>) -> R<()> {
        // One node per variable; blank ones have no object.
        struct Node {
            pos: Pos,
            step: Option<usize>,
            succ: HashSet<usize>,
            done: bool,
        }
        let mut nodes = vec![];
        let mut index = HashMap::new();
        let mut owner = HashMap::new();
        for (i, (s, _)) in steps.iter().enumerate() {
            for o in &s.lhs {
                match o {
                    Some(o) => {
                        owner.insert(*o, i);
                    }
                    None => nodes.push(Node { pos: s.rhs.pos, step: Some(i), succ: HashSet::new(), done: false }),
                }
            }
        }
        for o in &self.info.globals {
            index.insert(*o, nodes.len());
            let pos = self.info.objs[*o as usize].pos;
            nodes.push(Node { pos, step: owner.get(o).copied(), succ: HashSet::new(), done: false });
        }
        for n in &mut nodes {
            let Some(i) = n.step else { continue };
            // Functions are eliminated by following references through them.
            let (mut seen, mut work) = (HashSet::new(), steps[i].1.iter().copied().collect::<Vec<_>>());
            while let Some(o) = work.pop() {
                if !seen.insert(o) {
                    continue;
                }
                match index.get(&o) {
                    Some(v) => {
                        n.succ.insert(*v);
                    }
                    None => work.extend(self.func_deps.get(&o).into_iter().flatten()),
                }
            }
        }
        let mut slots: Vec<Option<InitStep>> = steps.into_iter().map(|s| Some(s.0)).collect();
        let open = |nodes: &[Node], i: usize| nodes[i].succ.iter().filter(|s| !nodes[**s].done).count();
        while let Some(i) = (0..nodes.len()).filter(|i| !nodes[*i].done).min_by_key(|i| (open(&nodes, *i), nodes[*i].pos)) {
            if open(&nodes, i) > 0 {
                // Is the variable itself on a cycle?
                let (mut seen, mut work) = (HashSet::new(), vec![i]);
                while let Some(n) = work.pop() {
                    for s in &nodes[n].succ {
                        if *s == i {
                            return err(nodes[i].pos, "initialization cycle or refers to itself");
                        }
                        if seen.insert(*s) {
                            work.push(*s);
                        }
                    }
                }
            }
            nodes[i].done = true;
            if let Some(s) = nodes[i].step.and_then(|s| slots[s].take()) {
                self.info.init.push(s);
            }
        }
        Ok(())
    }

    // ---- type expressions

    pub(crate) fn ty(&mut self, e: &Expr) -> R<Ty> {
        match self.try_ty(e)? {
            Some(t) => Ok(t),
            None => err(e.pos, format!("{} is not a type", text(e))),
        }
    }

    /// `Ok(None)` if `e` is syntactically or semantically an ordinary expression.
    pub(crate) fn try_ty(&mut self, e: &Expr) -> R<Option<Ty>> {
        let t = match &e.kind {
            ExprKind::Ident(n) => {
                let o = self.lookup(n, e.pos)?;
                match self.info.objs[o as usize].kind {
                    ObjKind::Type => self.info.objs[o as usize].ty,
                    _ => return Ok(None),
                }
            }
            ExprKind::Paren(x) => return self.try_ty(x),
            ExprKind::Star(x) => match self.try_ty(x)? {
                Some(t) => self.info.types.ptr(t),
                None => return Ok(None),
            },
            ExprKind::SliceType(x) => {
                let t = self.ty(x)?;
                self.info.types.slice(t)
            }
            ExprKind::ArrayType(len, x) => {
                let ArrayLen::Expr(n) = len else {
                    return err(e.pos, "invalid use of [...] array (outside a composite literal)");
                };
                let op = self.expr(n)?;
                let v = match op.val.as_ref().and_then(|v| v.to_int()) {
                    Some(v) if self.info.types.is_numeric(op.ty) => v,
                    _ if op.mode != Mode::Const => return err(n.pos, format!("array length {} (variable of type {}) must be constant", text(n), self.info.types.name(op.ty))),
                    _ => return err(n.pos, format!("array length {} must be integer", self.describe(n, &op))),
                };
                let Ok(v) = i64::try_from(v) else { return err(n.pos, format!("invalid array length {}", text(n))) };
                if v < 0 {
                    return err(n.pos, format!("invalid array length {}", text(n)));
                }
                let t = self.ty(x)?;
                self.info.types.mk(Kind::Array(v, t))
            }
            ExprKind::MapType(k, v) => {
                let k2 = self.ty(k)?;
                let v = self.ty(v)?;
                if !self.info.types.comparable(k2) {
                    return err(k.pos, format!("invalid map key type {}", self.info.types.name(k2)));
                }
                self.info.types.mk(Kind::Map(k2, v))
            }
            ExprKind::ChanType(d, x) => {
                let t = self.ty(x)?;
                self.info.types.mk(Kind::Chan(*d, t))
            }
            ExprKind::FuncType(s) => self.sig(s)?,
            ExprKind::StructType(fields) => {
                let mut out: Vec<FieldT> = vec![];
                for f in fields {
                    let ty = self.ty(&f.ty)?;
                    if f.name.name != "_" && out.iter().any(|o| o.name == f.name.name) {
                        return err(f.name.pos, format!("{} redeclared", f.name.name));
                    }
                    out.push(FieldT { name: f.name.name.clone(), ty, embedded: f.embedded, tag: f.tag.clone().unwrap_or_default() });
                }
                self.info.types.mk(Kind::Struct(out))
            }
            ExprKind::InterfaceType(elems) => {
                let mut methods: Vec<(String, Ty)> = vec![];
                for el in elems {
                    match el {
                        InterfaceElem::Method(n, s) => {
                            let t = self.sig(s)?;
                            if methods.iter().any(|m| m.0 == n.name) {
                                return err(n.pos, format!("duplicate method {}", n.name));
                            }
                            methods.push((n.name.clone(), t));
                        }
                        InterfaceElem::Embedded(x) => {
                            if matches!(x.kind, ExprKind::Binary(..) | ExprKind::Unary(..)) {
                                return unsupported(x.pos, "type sets");
                            }
                            let t = self.ty(x)?;
                            if self.info.types.under(t) == INVALID {
                                return err(x.pos, "invalid recursive type");
                            }
                            let Kind::Interface(m) = self.info.types.ukind(t).clone() else {
                                return unsupported(x.pos, "type sets");
                            };
                            for (n, t) in m {
                                match methods.iter().find(|m| m.0 == n) {
                                    Some(old) if old.1 != t => return err(x.pos, format!("duplicate method {n}")),
                                    Some(_) => {}
                                    None => methods.push((n, t)),
                                }
                            }
                        }
                    }
                }
                methods.sort();
                self.info.types.mk(Kind::Interface(methods))
            }
            ExprKind::Index(x, _) if self.try_ty(x)?.is_some() => return unsupported(e.pos, "type instantiation"),
            ExprKind::Selector(..) | ExprKind::Index(..) => return Ok(None),
            _ => return Ok(None),
        };
        self.info.tv.insert(e.id, TV { mode: Mode::Type, ty: t, val: None });
        Ok(Some(t))
    }

    pub(crate) fn sig(&mut self, s: &FuncType) -> R<Ty> {
        let mut params = vec![];
        for p in &s.params {
            params.push(self.ty(&p.ty)?);
        }
        if s.variadic {
            let l = params.last_mut().unwrap();
            *l = self.info.types.slice(*l);
        }
        let mut results = vec![];
        for p in &s.results {
            results.push(self.ty(&p.ty)?);
        }
        Ok(self.info.types.mk(Kind::Func(Sig { params, results, variadic: s.variadic })))
    }
}

impl Info {
    /// Finds field or method `name` in `t` by breadth-first search through
    /// embedded fields. Returns the selection and its type (for a method, the
    /// signature), and whether a pointer was traversed. Oracle: types2/lookup.go.
    pub fn find(&self, t: Ty, name: &str) -> Option<(Selection, Ty, bool)> {
        let types = &self.types;
        let (start, is_ptr) = match types.kind(t) {
            Kind::Pointer(e) => (*e, true),
            Kind::Named(_) => match types.ukind(t) {
                // A named pointer type has no methods, but its fields are accessible.
                Kind::Pointer(e) if matches!(types.ukind(*e), Kind::Struct(_)) => (types.under(*e), true),
                _ => (t, false),
            },
            _ => (t, false),
        };
        if is_ptr && types.is_interface(start) {
            return None;
        }
        let mut current = vec![(start, vec![], is_ptr)];
        let mut seen = HashSet::new();
        while !current.is_empty() {
            let mut found: Option<(Selection, Ty, bool)> = None;
            let (mut count, mut next) = (0, vec![]);
            for (t, path, ind) in current {
                if let Some(n) = types.as_named(t) {
                    if !seen.insert(t) {
                        continue;
                    }
                    if let Some(m) = n.methods.iter().find(|m| m.name == name) {
                        count += 1;
                        let kind = SelKind::Method { obj: m.obj, ptr_recv: m.ptr_recv };
                        found = Some((Selection { path, kind }, m.sig, ind));
                        continue;
                    }
                }
                match types.ukind(t) {
                    Kind::Struct(fields) => {
                        for (i, f) in fields.iter().enumerate() {
                            let mut p = path.clone();
                            p.push(i);
                            if f.name == name {
                                count += 1;
                                found = Some((Selection { path: p, kind: SelKind::Field }, f.ty, ind));
                            } else if f.embedded {
                                let (ft, ptr) = match types.kind(f.ty) {
                                    Kind::Pointer(e) => (*e, true),
                                    _ => (f.ty, false),
                                };
                                next.push((ft, p, ind || ptr));
                            }
                        }
                    }
                    Kind::Interface(m) => {
                        if let Some(i) = m.iter().position(|m| m.0 == name) {
                            count += 1;
                            found = Some((Selection { path, kind: SelKind::Interface { index: i } }, m[i].1, ind));
                        }
                    }
                    _ => {}
                }
            }
            match count {
                0 => current = next,
                1 => return found,
                _ => return None, // ambiguous
            }
        }
        None
    }

    /// The first method of interface `iface` that `t` lacks, with a reason.
    pub fn missing_method(&self, t: Ty, iface: Ty) -> Option<String> {
        let Kind::Interface(want) = self.types.ukind(iface) else { return None };
        for (name, sig) in want {
            match self.find(t, name) {
                Some((Selection { kind: SelKind::Field, .. }, ..)) | None => return Some(format!("(missing method {name})")),
                Some((_, s, _)) if s != *sig => {
                    return Some(format!(
                        "(wrong type for method {name})\n\t\thave {name}{}\n\t\twant {name}{}",
                        &self.types.name(s)[4..],
                        &self.types.name(*sig)[4..]
                    ))
                }
                Some((Selection { kind: SelKind::Method { ptr_recv: true, .. }, .. }, _, false)) => {
                    return Some(format!("(method {name} has pointer receiver)"))
                }
                _ => {}
            }
        }
        None
    }
}

/// Source-like text of an expression for messages. Oracle: syntax/printer.go.
pub fn text(e: &Expr) -> String {
    let list = |v: &[Expr]| v.iter().map(text).collect::<Vec<_>>().join(", ");
    match &e.kind {
        ExprKind::Ident(n) => n.clone(),
        ExprKind::Int(s) | ExprKind::Float(s) => s.clone(),
        ExprKind::Imag(s) => format!("{s}i"),
        ExprKind::Char(c) => format!("{:?}", char::from_u32(*c).unwrap_or('?')),
        ExprKind::Str(s) => format!("{:?}", String::from_utf8_lossy(s)),
        ExprKind::CompositeLit { ty, .. } => format!("{}{{…}}", ty.as_ref().map(|t| text(t)).unwrap_or_default()),
        ExprKind::FuncLit { .. } => "func literal".into(),
        ExprKind::Paren(x) => format!("({})", text(x)),
        ExprKind::Selector(x, s) => format!("{}.{}", text(x), s.name),
        ExprKind::Index(x, i) => format!("{}[{}]", text(x), list(i)),
        ExprKind::Slice(x, _) => format!("{}[:]", text(x)),
        ExprKind::TypeAssert(x, t) => format!("{}.({})", text(x), t.as_ref().map(|t| text(t)).unwrap_or("type".into())),
        ExprKind::Call { fun, args, spread } => format!("{}({}{})", text(fun), list(args), if *spread { "..." } else { "" }),
        ExprKind::Star(x) => format!("*{}", text(x)),
        ExprKind::Unary(op, x) => {
            let o = match op {
                UnOp::Neg => "-", UnOp::Plus => "+", UnOp::Not => "!", UnOp::Compl => "^", UnOp::Addr => "&",
                UnOp::Recv => "<-", UnOp::Tilde => "~",
            };
            format!("{o}{}", text(x))
        }
        ExprKind::Binary(op, x, y) => format!("{} {} {}", text(x), op.text(), text(y)),
        ExprKind::SliceType(x) => format!("[]{}", text(x)),
        _ => "type".into(),
    }
}
