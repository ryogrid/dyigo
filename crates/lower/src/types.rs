//! Checker types to concrete types, and method sets.

use crate::{Env, Lower, TE};
use dyigo_tir::types::{method_order, unqualified, INVALID};
use dyigo_tir::*;
use dyigo_types2 as t2;
use dyigo_types2::store::is_exported;
use dyigo_types2::{BasicKind, ObjId, PkgId};
use dyigo_syntax::hash::{HashMap, HashSet};
use std::collections::BTreeSet;
use std::rc::Rc;

pub(crate) struct NamedInfo {
    /// The checker's type, possibly an instance, and the environment to read it in.
    t: t2::Ty,
    env: Rc<Env>,
    pub targs: Vec<Ty>,
    methods: Vec<ObjId>,
}

/// Which methods can be called through interfaces (`live_methods`).
#[derive(Default)]
pub(crate) struct Live {
    types: HashSet<Ty>,
    /// Methods not compiled yet, by name and signature.
    waiting: HashMap<(String, Ty), Vec<(Ty, usize)>>,
    called: HashSet<(String, Ty)>,
    /// Types searched for interfaces so far.
    scanned: usize,
}

/// What a field or method name refers to in a type.
#[derive(Clone, Debug)]
pub(crate) enum Found {
    Field,
    /// Declared method of a named type, by index.
    Method { named: Ty, index: usize },
    /// Method of an interface, by index.
    Interface { index: usize },
}

impl Lower<'_> {
    pub(crate) fn make_env(&mut self, tparams: &[t2::Ty], targs: &[Ty]) -> Rc<Env> {
        if tparams.is_empty() {
            return Rc::default();
        }
        let mut id: Vec<Ty> = tparams.iter().map(|t| t.0).collect();
        id.extend(targs);
        let n = self.env_keys.len() as u32 + 1;
        let key = *self.env_keys.entry(id).or_insert(n);
        Rc::new(Env { key, map: tparams.iter().copied().zip(targs.iter().copied()).collect() })
    }

    pub(crate) fn qualified(&self, pkg: PkgId, name: &str) -> String {
        if is_exported(name) || pkg.is_nil() { name.to_string() } else { format!("{}.{name}", self.c.package(pkg).path) }
    }
    pub(crate) fn obj_name(&self, o: ObjId) -> String {
        let o = self.c.obj(o);
        self.qualified(o.pkg, &o.name)
    }

    /// The concrete type for a checker type in the current environment.
    pub(crate) fn to_c(&mut self, t: t2::Ty) -> Ty {
        let key = (self.env.key, t);
        if let Some(c) = self.type_cache.get(&key) {
            return *c;
        }
        let c = self.to_c1(t);
        self.type_cache.insert(key, c);
        c
    }
    fn to_c1(&mut self, t: t2::Ty) -> Ty {
        use t2::Type as T;
        match self.c.ty(t).clone() {
            T::Basic(k, _) => basic(k),
            T::Array { len, elem } => {
                let e = self.to_c(elem);
                self.p.types.mk(Kind::Array(len, e))
            }
            T::Slice(e) => {
                let e = self.to_c(e);
                self.p.types.slice(e)
            }
            T::Pointer(e) => {
                let e = self.to_c(e);
                self.p.types.ptr(e)
            }
            T::Map { key, elem } => {
                let (k, v) = (self.to_c(key), self.to_c(elem));
                self.p.types.mk(Kind::Map(k, v))
            }
            T::Chan { dir, elem } => {
                let e = self.to_c(elem);
                let d = match dir {
                    dyigo_syntax::ast::ChanDir::Both => types::ChanDir::Both,
                    dyigo_syntax::ast::ChanDir::Send => types::ChanDir::Send,
                    dyigo_syntax::ast::ChanDir::Recv => types::ChanDir::Recv,
                };
                self.p.types.mk(Kind::Chan(d, e))
            }
            T::Struct { fields, tags } => {
                let mut out = vec![];
                for (i, f) in fields.iter().enumerate() {
                    let ty = self.c.obj_type(*f);
                    out.push(Field {
                        name: self.obj_name(*f),
                        ty: self.to_c(ty),
                        embedded: self.c.is_embedded(*f),
                        tag: tags.get(i).cloned().unwrap_or_default(),
                    });
                }
                self.p.types.mk(Kind::Struct(out))
            }
            T::Signature(_) => {
                let s = self.sig(t);
                self.p.types.mk(Kind::Func(s))
            }
            T::Interface(_) => {
                let set = self.c.iface_type_set(t);
                let mut m = vec![];
                for f in &set.methods {
                    let ft = self.c.obj_type(*f);
                    m.push((self.obj_name(*f), self.to_c(ft)));
                }
                m.sort_by(|a, b| method_order(&a.0).cmp(&method_order(&b.0)));
                self.p.types.mk(Kind::Interface(m))
            }
            T::TypeParam(p) => match self.env.map.get(&t) {
                Some(c) => *c,
                None => panic!("type parameter {} without argument", self.c.name(p.obj)),
            },
            T::Alias(_) => {
                let a = self.c.unalias(t);
                self.to_c(a)
            }
            T::Named(n) => self.named_type(t, &n),
            T::Union(_) | T::Tuple(_) | T::Nil => INVALID,
        }
    }

    /// The signature without receiver.
    pub(crate) fn sig(&mut self, t: t2::Ty) -> Sig {
        let s = self.c.sig(t).clone();
        let mut list = |v: &[ObjId]| -> Vec<Ty> {
            v.iter()
                .map(|o| {
                    let t = self.c.obj_type(*o);
                    self.to_c(t)
                })
                .collect()
        };
        Sig { params: list(&s.params), results: list(&s.results), variadic: s.variadic }
    }

    fn named_type(&mut self, t: t2::Ty, n: &t2::Named) -> Ty {
        let (orig, targs) = match &n.inst {
            Some(i) => (i.orig, i.targs.iter().map(|t| self.to_c(*t)).collect::<Vec<_>>()),
            None => (t, vec![]),
        };
        let obj = self.c.obj(self.c.named(orig).obj).clone();
        // A type declared in a generic function is distinct for each instance of it.
        let local = obj.pkg.is_some() && obj.parent != self.c.package(obj.pkg).scope;
        let env_key = if local { self.env.key } else { 0 };
        let key = (orig, targs.clone(), env_key);
        if let Some(c) = self.named.get(&key) {
            return *c;
        }
        let mut name = obj.name.to_string();
        if obj.pkg.is_some() {
            name = format!("{}.{name}", self.c.package(obj.pkg).name);
        }
        let list = |l: &Self, v: &[Ty]| v.iter().map(|t| l.p.types.link_name(*t)).collect::<Vec<_>>().join(",");
        // Types declared in generic functions also show the arguments of those. The
        // keys are the type parameters followed by the arguments.
        let outer = self.env_keys.iter().find(|e| *e.1 == env_key).map_or(vec![], |e| e.0[e.0.len() / 2..].to_vec());
        name = match (list(self, &outer), list(self, &targs)) {
            (a, b) if a.is_empty() && b.is_empty() => name,
            (a, b) if a.is_empty() || b.is_empty() => format!("{name}[{a}{b}]"),
            (a, b) => format!("{name}[{a};{b}]"),
        };
        let pkg = if obj.pkg.is_some() { self.c.package(obj.pkg).path.clone() } else { String::new() };
        let c = self.p.types.new_named(name, pkg, self.type_gens.get(&self.c.named(orig).obj).copied().unwrap_or(0));
        self.named.insert(key, c);
        let mut methods = vec![];
        let mut decls = vec![];
        for (i, m) in self.c.named(orig).methods.clone().into_iter().enumerate() {
            let generic = match self.c.ty(self.c.obj_type(m)) {
                t2::Type::Signature(s) => !s.tparams.is_empty(),
                _ => false,
            };
            methods.push(MethodDecl { name: self.obj_name(m), ptr_recv: self.c.has_ptr_recv(m), decl: i as u32, sig: INVALID, generic });
            decls.push(m);
        }
        self.named_info.push(NamedInfo { t, env: self.env.clone(), targs, methods: decls });
        // The underlying type may refer back to `c`, which is known by now.
        let u = self.c.underlying(t);
        let u = self.to_c(u);
        let Kind::Named(i) = *self.p.types.kind(c) else { unreachable!() };
        self.p.types.named[i as usize].underlying = self.p.types.under(u);
        self.p.types.named[i as usize].methods = methods;
        c
    }

    fn named_index(&self, t: Ty) -> usize {
        match self.p.types.kind(t) {
            Kind::Named(i) => *i as usize,
            _ => unreachable!(),
        }
    }
    pub(crate) fn targs_of(&self, named: Ty) -> Vec<Ty> {
        self.named_info[self.named_index(named)].targs.clone()
    }
    /// The declaration of a method (the generic one for an instantiated type).
    pub(crate) fn method_decl(&self, named: Ty, index: usize) -> ObjId {
        self.named_info[self.named_index(named)].methods[index]
    }
    /// The signature of a method without receiver.
    fn method_sig(&mut self, named: Ty, index: usize) -> Ty {
        let n = self.named_index(named);
        let m = &self.p.types.named[n].methods[index];
        if m.sig != INVALID || m.generic {
            return m.sig;
        }
        let (t, env) = (self.named_info[n].t, self.named_info[n].env.clone());
        let saved = std::mem::replace(&mut self.env, env);
        let f = self.c.named_method(t, index as isize);
        let ft = self.c.obj_type(f);
        let sig = self.to_c(ft);
        self.env = saved;
        self.p.types.named[n].methods[index].sig = sig;
        sig
    }

    /// Finds a field or method by breadth-first search through embedded
    /// fields: path, what it is, its type, and whether a pointer was followed.
    pub(crate) fn find(&mut self, t: Ty, name: &str) -> Option<(Vec<usize>, Found, Ty, bool)> {
        let types = &self.p.types;
        let (start, is_ptr) = match types.kind(t) {
            Kind::Pointer(e) => (*e, true),
            Kind::Named(_) => match types.ukind(t) {
                Kind::Pointer(e) if matches!(types.ukind(*e), Kind::Struct(_)) => (types.under(*e), true),
                _ => (t, false),
            },
            _ => (t, false),
        };
        if is_ptr && types.is_interface(start) {
            return None;
        }
        let mut current = vec![(start, vec![], is_ptr)];
        let mut seen = HashSet::default();
        while !current.is_empty() {
            let mut found = vec![];
            let mut next = vec![];
            for (t, path, ind) in current {
                let types = &self.p.types;
                if let Some(n) = types.as_named(t) {
                    if !seen.insert(t) {
                        continue;
                    }
                    if let Some(index) = n.methods.iter().position(|m| m.name == name) {
                        found.push((path, Found::Method { named: t, index }, INVALID, ind));
                        continue;
                    }
                }
                match types.ukind(t) {
                    Kind::Struct(fields) => {
                        for (i, f) in fields.iter().enumerate() {
                            let mut p: Vec<usize> = path.clone();
                            p.push(i);
                            if f.name == name {
                                found.push((p, Found::Field, f.ty, ind));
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
                        if let Some(index) = m.iter().position(|m| m.0 == name) {
                            found.push((path, Found::Interface { index }, m[index].1, ind));
                        }
                    }
                    _ => {}
                }
            }
            match found.len() {
                0 => current = next,
                1 => {
                    let (p, f, mut t, ind) = found.pop().unwrap();
                    if let Found::Method { named, index } = f {
                        t = self.method_sig(named, index);
                    }
                    return Some((p, f, t, ind));
                }
                _ => return None,
            }
        }
        None
    }

    /// Methods callable on a value of type `t` stored in an interface.
    fn method_set(&mut self, t: Ty) -> Vec<(String, Ty)> {
        let types = &self.p.types;
        let mut names = BTreeSet::new();
        let (mut work, mut seen) = (vec![t], HashSet::default());
        while let Some(t) = work.pop() {
            let t = match types.kind(t) {
                Kind::Pointer(e) => *e,
                _ => t,
            };
            if !seen.insert(t) {
                continue;
            }
            if let Some(n) = types.as_named(t) {
                names.extend(n.methods.iter().filter(|m| !m.generic && m.name != "_" && unqualified(&m.name) != "_").map(|m| m.name.clone()));
            }
            match types.ukind(t) {
                Kind::Struct(f) => work.extend(f.iter().filter(|f| f.embedded).map(|f| f.ty)),
                Kind::Interface(m) => names.extend(m.iter().map(|m| m.0.clone())),
                _ => {}
            }
        }
        let mut out = vec![];
        for n in names {
            match self.find(t, &n) {
                Some((_, Found::Method { named, index }, sig, ind)) => {
                    let m = &self.p.types.as_named(named).unwrap().methods[index];
                    if !m.generic && (!m.ptr_recv || ind) {
                        out.push((n, sig));
                    }
                }
                Some((_, Found::Interface { .. }, sig, _)) => out.push((n, sig)),
                _ => {}
            }
        }
        out.sort_by(|a, b| method_order(&a.0).cmp(&method_order(&b.0)));
        out
    }

    /// Notes that values of a concrete type are stored in interfaces.
    pub(crate) fn need_methods(&mut self, t: Ty) {
        if !self.p.types.is_interface(t) {
            self.need_type(t);
        }
    }
    fn need_type(&mut self, t: Ty) {
        if self.live.types.insert(t) {
            self.iface_queue.push(t);
        }
    }

    /// A type whose values can be in interfaces: lists its methods, and goes on
    /// to the types reflection can reach from it.
    pub(crate) fn live_type(&mut self, t: Ty) {
        if !self.p.types.is_interface(t) {
            let set = self.method_set(t);
            let table: Vec<_> = set.into_iter().map(|(name, sig)| IfaceMethod { name, sig, func: None, direct: None }).collect();
            for (i, m) in table.iter().enumerate() {
                self.live.waiting.entry((m.name.clone(), m.sig)).or_default().push((t, i));
            }
            if !table.is_empty() {
                self.p.methods.insert(t, table);
            }
            // The method set of the pointer type can be larger.
            let embeds = matches!(self.p.types.kind(t), Kind::Struct(f) if f.iter().any(|f| f.embedded));
            if embeds || self.p.types.as_named(t).is_some() {
                let p = self.p.types.ptr(t);
                self.need_type(p);
            }
        }
        let parts = match self.p.types.ukind(t) {
            Kind::Pointer(e) | Kind::Slice(e) | Kind::Array(_, e) | Kind::Chan(_, e) => vec![*e],
            Kind::Map(k, v) => vec![*k, *v],
            Kind::Struct(f) => f.iter().map(|f| f.ty).collect(),
            Kind::Func(s) => s.params.iter().chain(&s.results).copied().collect(),
            _ => vec![],
        };
        parts.into_iter().for_each(|t| self.need_type(t));
    }

    /// Compiles the methods that became callable through interfaces since the
    /// last time: those that match a method of any interface type, or all
    /// exported ones if reflection looks methods up. Returns whether there were any.
    pub(crate) fn live_methods(&mut self) -> bool {
        while self.live.scanned < self.p.types.len() {
            if let Kind::Interface(m) = self.p.types.kind(self.live.scanned as Ty) {
                let m = m.clone();
                self.live.called.extend(m);
            }
            self.live.scanned += 1;
        }
        let reflect = ["reflect.Value.Method", "reflect.Value.MethodByName", "reflect.(*rtype).Method", "reflect.(*rtype).MethodByName"];
        let all = reflect.iter().any(|s| self.symbols.contains_key(*s));
        let mut ready: Vec<_> = self.live.waiting.keys().filter(|k| self.live.called.contains(*k) || (all && is_exported(&k.0))).cloned().collect();
        // Everything must be the same in each run, for the cache of objects.
        ready.sort();
        for k in &ready {
            for (t, i) in self.live.waiting.remove(k).unwrap() {
                let f = self.wrapper_or_method(t, &k.0, k.1);
                let d = all.then(|| {
                    let Kind::Func(s) = self.p.types.kind(k.1).clone() else { unreachable!() };
                    self.direct_method(t, &k.0, &s)
                });
                let m = &mut self.p.methods.get_mut(&t).unwrap()[i];
                (m.func, m.direct) = (Some(f), d);
            }
        }
        !ready.is_empty()
    }

    /// Puts a function into the package of the named types it is made for, the
    /// last one in dependency order. So code of the library that depends on types
    /// of a program is not mixed with code that can be cached.
    pub(crate) fn place(&mut self, f: FuncId, types: &[Ty]) {
        let mut work = types.to_vec();
        let mut best = None;
        while let Some(t) = work.pop() {
            match self.p.types.kind(t) {
                Kind::Named(i) => {
                    work.extend(&self.named_info[*i as usize].targs);
                    let pkg = &self.p.types.named[*i as usize].pkg;
                    best = best.max(self.package_order.get(pkg).map(|n| (*n, pkg.clone())));
                }
                Kind::Pointer(e) | Kind::Slice(e) | Kind::Array(_, e) | Kind::Chan(_, e) => work.push(*e),
                Kind::Map(k, v) => work.extend([*k, *v]),
                Kind::Struct(f) => work.extend(f.iter().map(|f| f.ty)),
                Kind::Func(s) => work.extend(s.params.iter().chain(&s.results)),
                _ => {}
            }
        }
        let own = self.package_order.get(&self.p.funcs[f as usize].package).copied();
        if let Some((n, pkg)) = best {
            if own.is_none_or(|o| o < n) {
                self.p.funcs[f as usize].package = pkg;
            }
        }
    }

    /// A function taking the receiver itself as first argument: the method, if it
    /// is declared for type `t`. `s` is the signature without receiver.
    pub(crate) fn direct_method(&mut self, t: Ty, name: &str, s: &Sig) -> FuncId {
        let key = (t, name.to_string());
        if let Some(f) = self.direct_methods.get(&key) {
            return *f;
        }
        // It does not belong to the code that is being lowered.
        let at = std::mem::replace(&mut self.at, 0);
        let f = self.make_direct_method(t, name, s);
        self.at = at;
        self.direct_methods.insert(key, f);
        f
    }
    fn make_direct_method(&mut self, t: Ty, name: &str, s: &Sig) -> FuncId {
        let (path, found, ..) = self.find(t, name).unwrap_or_else(|| panic!("no method {name}"));
        if let (Found::Method { named, index }, []) = (&found, &path[..]) {
            let ptr_recv = self.p.types.as_named(*named).unwrap().methods[*index].ptr_recv;
            if ptr_recv == matches!(self.p.types.kind(t), Kind::Pointer(_)) {
                return self.func_instance(self.method_decl(*named, *index), self.targs_of(*named));
            }
        }
        let f = self.new_func(&format!("{}.{name}$direct", self.p.types.name(t)), &self.method_name(t, name));
        self.p.funcs[f as usize].wrapper = true;
        self.place(f, &[t]);
        self.enter(f, false);
        let recv = self.new_var("", t);
        let mut args = self.synthetic_signature(s);
        self.p.funcs[f as usize].params.insert(0, recv);
        let r = self.var(recv);
        let callee = self.method_callee(r, &path, &found, vec![], &mut args);
        if let Callee::Static(m) = callee {
            self.p.funcs[f as usize].wrapper_of = Some(m);
        }
        self.call_and_return(callee, args);
        self.leave();
        f
    }

    /// The function that an itab has for method `name` of `t`.
    fn wrapper_or_method(&mut self, t: Ty, name: &str, sig: Ty) -> FuncId {
        // The receiver of a method with a pointer receiver is the data word.
        if let Some((path, Found::Method { named, index }, ..)) = self.find(t, name) {
            if matches!(self.p.types.kind(t), Kind::Pointer(_)) && path.is_empty() && self.p.types.as_named(named).unwrap().methods[index].ptr_recv {
                let Kind::Func(s) = self.p.types.kind(sig).clone() else { unreachable!() };
                return self.direct_method(t, name, &s);
            }
        }
        self.wrapper(t, name, sig)
    }
    /// A function calling method `name` of `t` with the interface data word as receiver.
    fn wrapper(&mut self, t: Ty, name: &str, sig: Ty) -> FuncId {
        let Kind::Func(s) = self.p.types.kind(sig).clone() else { unreachable!() };
        let f = self.new_func(&format!("{}.{name}$iface", self.p.types.name(t)), &self.method_name(t, name));
        self.p.funcs[f as usize].wrapper = true;
        self.place(f, &[t]);
        self.enter(f, false);
        let word = self.new_var("", Basic::UnsafePointer.ty());
        let mut args = self.synthetic_signature(&s);
        self.p.funcs[f as usize].params.insert(0, word);
        let w = self.var(word);
        let recv = if self.p.types.is_direct(t) {
            TE::new(t, ExprKind::Convert(Box::new(w)))
        } else {
            let pt = self.p.types.ptr(t);
            TE::new(pt, w.kind).deref(&self.p.types)
        };
        let (path, found, ..) = self.find(t, name).unwrap();
        if let (Kind::Pointer(e), Found::Method { named, index }, []) = (self.p.types.kind(t).clone(), &found, &path[..]) {
            // Oracle: methodWrapper in cmd/compile/internal/noder/reader.go.
            if e == *named && !self.p.types.as_named(e).unwrap().methods[*index].ptr_recv {
                if let Some(panicwrap) = self.runtime_function("runtime.rtPanicWrap") {
                    let nil = TE::new(Basic::Bool.ty(), ExprKind::IsNil(Box::new(recv.clone())));
                    let n = self.p.types.as_named(e).unwrap();
                    let full = format!("{}.{}", n.pkg, unqualified(&n.name));
                    let args = [full.as_str(), unqualified(name)].map(|s| TE::new(Basic::String.ty(), ExprKind::Str(s.into())));
                    let call = Stmt::Call { dsts: vec![], callee: Callee::Static(panicwrap), args: args.to_vec(), link: Link::Known };
                    self.push(Stmt::If(nil, vec![call], vec![]));
                }
            }
        }
        let callee = self.method_callee(recv, &path, &found, vec![], &mut args);
        if let Callee::Static(m) = callee {
            self.p.funcs[f as usize].wrapper_of = Some(m);
        }
        self.call_and_return(callee, args);
        self.leave();
        f
    }

    /// Creates unnamed parameters and results for a signature in the current
    /// function and returns references to the parameters.
    pub(crate) fn synthetic_signature(&mut self, s: &Sig) -> Vec<TE> {
        let f = self.cur() as usize;
        let mut args = vec![];
        for t in &s.params {
            let v = self.new_var("", *t);
            self.p.funcs[f].params.push(v);
            args.push(self.var(v));
        }
        for t in &s.results {
            let v = self.new_var("", *t);
            self.p.funcs[f].results.push(v);
        }
        args
    }
    pub(crate) fn call_and_return(&mut self, callee: Callee, args: Vec<TE>) {
        let results = self.p.funcs[self.cur() as usize].results.clone();
        for r in &results {
            self.reassigned(*r);
        }
        self.push(Stmt::Call { dsts: results.into_iter().map(Some).collect(), callee, args, link: Link::Known });
        self.push(Stmt::Return);
    }
}

fn basic(k: BasicKind) -> Ty {
    use BasicKind as K;
    match k {
        K::Bool | K::UntypedBool => Basic::Bool,
        K::Int | K::UntypedInt => Basic::Int,
        K::Int8 => Basic::Int8,
        K::Int16 => Basic::Int16,
        K::Int32 | K::UntypedRune => Basic::Int32,
        K::Int64 => Basic::Int64,
        K::Uint => Basic::Uint,
        K::Uint8 => Basic::Uint8,
        K::Uint16 => Basic::Uint16,
        K::Uint32 => Basic::Uint32,
        K::Uint64 => Basic::Uint64,
        K::Uintptr => Basic::Uintptr,
        K::Float32 => Basic::Float32,
        K::Float64 | K::UntypedFloat => Basic::Float64,
        K::Complex64 => Basic::Complex64,
        K::Complex128 | K::UntypedComplex => Basic::Complex128,
        K::String | K::UntypedString => Basic::String,
        K::UnsafePointer | K::UntypedNil => Basic::UnsafePointer,
        K::Invalid => return INVALID,
    }
    .ty()
}

