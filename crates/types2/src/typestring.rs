//! Port of types2/typestring.go, and of the printing parts of object.go,
//! selection.go and format.go.

use crate::context::Context;
use crate::store::is_exported;
use crate::types::*;
use dyigo_syntax::ast::ChanDir;
use std::collections::HashSet;
use std::fmt::Write;

/// How package names are printed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Qualifier {
    /// Relative to the package being checked, with the path if names are ambiguous.
    Check,
    /// The full import path of every package.
    Full,
    /// Relative to the package being checked, otherwise the import path (`RelativeTo`).
    Relative,
}

pub struct TypeWriter<'a> {
    c: &'a Checker,
    pub buf: String,
    seen: HashSet<Ty>,
    qf: Qualifier,
    /// If set, writes an unambiguous hash instead of readable text.
    ctxt: Option<&'a Context>,
    tparams: TyList,
    pub param_names: bool,
    /// Tag the first unexported struct field with its package.
    pub pkg_info: bool,
    tp_subscripts: bool,
}

/// Quotes like strconv.Quote.
pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\x0b' => out.push_str("\\v"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => write!(out, "\\x{:02x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl<'a> TypeWriter<'a> {
    pub fn new(c: &'a Checker, qf: Qualifier) -> TypeWriter<'a> {
        TypeWriter { c, buf: String::new(), seen: HashSet::new(), qf, ctxt: None, tparams: no_types(), param_names: true, pkg_info: false, tp_subscripts: false }
    }
    /// Interfaces in hashed types must have their type sets computed.
    pub fn hasher(c: &'a Checker, ctxt: &'a Context) -> TypeWriter<'a> {
        TypeWriter { param_names: false, ctxt: Some(ctxt), ..TypeWriter::new(c, Qualifier::Full) }
    }

    fn byte(&mut self, b: char) {
        if self.ctxt.is_some() {
            self.buf.push(if b == ' ' { '#' } else { b });
            return;
        }
        self.buf.push(b);
        if b == ',' || b == ';' {
            self.buf.push(' ');
        }
    }
    fn error(&mut self, msg: &str) {
        assert!(self.ctxt.is_none(), "{msg}");
        write!(self.buf, "<{msg}>").unwrap();
    }

    pub fn typ(&mut self, t: Ty) {
        if !self.seen.insert(t) {
            if self.ctxt.is_some() {
                return self.buf.push('@'); // a hash may collide
            }
            return self.error("cycle");
        }
        self.typ1(t);
        self.seen.remove(&t);
    }
    fn typ1(&mut self, t: Ty) {
        let c = self.c;
        match c.ty(t) {
            Type::Nil => self.error("nil"),
            Type::Basic(_, name) => {
                if is_exported(name) {
                    self.type_name(c.scope_lookup(c.package(c.unsafe_pkg).scope, name));
                } else {
                    self.buf.push_str(name);
                }
            }
            Type::Array { len, elem } => {
                self.byte('[');
                write!(self.buf, "{len}").unwrap();
                self.byte(']');
                self.typ(*elem);
            }
            Type::Slice(e) => {
                self.buf.push_str("[]");
                self.typ(*e);
            }
            Type::Struct { fields, tags } => {
                self.buf.push_str("struct{");
                for (i, f) in fields.iter().enumerate() {
                    if i > 0 {
                        self.byte(';');
                    }
                    let f = c.obj(*f);
                    let annotate = self.qf == Qualifier::Full && self.pkg_info && !is_exported(&f.name);
                    if annotate {
                        self.pkg_info = false; // only tag once
                    }
                    if !matches!(f.kind, ObjKind::Var { embedded: true, .. }) {
                        self.buf.push_str(&f.name);
                        self.byte(' ');
                    }
                    self.typ(f.typ);
                    if annotate {
                        write!(self.buf, " /* package {} */ ", c.package(f.pkg).path).unwrap();
                    }
                    if let Some(tag) = tags.get(i).filter(|t| !t.is_empty()) {
                        self.byte(' ');
                        self.buf.push_str(&quote(tag));
                    }
                }
                self.byte('}');
            }
            Type::Pointer(e) => {
                self.byte('*');
                self.typ(*e);
            }
            Type::Tuple(v) => self.tuple(v, false),
            Type::Signature(s) => {
                self.buf.push_str("func");
                self.signature(s);
            }
            Type::Union(terms) => {
                for (i, t) in terms.iter().enumerate() {
                    if i > 0 {
                        self.buf.push_str(" | ");
                    }
                    if t.tilde {
                        self.byte('~');
                    }
                    self.typ(t.typ);
                }
            }
            Type::Interface(it) => self.interface(t, it),
            Type::Map { key, elem } => {
                self.buf.push_str("map[");
                self.typ(*key);
                self.byte(']');
                self.typ(*elem);
            }
            Type::Chan { dir, elem } => {
                let mut parens = false;
                self.buf.push_str(match dir {
                    ChanDir::Both => {
                        parens = matches!(c.ty(*elem), Type::Chan { dir: ChanDir::Recv, .. });
                        "chan "
                    }
                    ChanDir::Send => "chan<- ",
                    ChanDir::Recv => "<-chan ",
                });
                if parens {
                    self.byte('(');
                }
                self.typ(*elem);
                if parens {
                    self.byte(')');
                }
            }
            Type::Named(n) => {
                if let Some(x) = self.ctxt {
                    write!(self.buf, "{}", x.get_id(t)).unwrap();
                }
                self.type_name(n.obj);
                if let Some(inst) = &n.inst {
                    self.type_list(&inst.targs);
                } else if self.ctxt.is_none() && !n.tparams.is_empty() {
                    self.tparam_list(&n.tparams);
                }
            }
            Type::TypeParam(p) => {
                if p.obj.is_nil() {
                    return self.error("unnamed type parameter");
                }
                if let Some(i) = self.tparams.iter().position(|x| *x == t) {
                    write!(self.buf, "${i}").unwrap();
                    return;
                }
                let o = c.obj(p.obj);
                self.buf.push_str(&o.name);
                if self.tp_subscripts || self.ctxt.is_some() {
                    let s: String = p.id.to_string().chars().map(|d| char::from_u32('₀' as u32 + d as u32 - '0' as u32).unwrap()).collect();
                    self.buf.push_str(&s);
                }
                // Avoid confusion with a predeclared type of the same name.
                if self.ctxt.is_none() && c.scope_lookup(c.universe, &o.name).is_some() {
                    write!(self.buf, " /* with {} declared at {} */", o.name, c.source.borrow().position(o.pos)).unwrap();
                }
            }
            Type::Alias(a) => {
                self.type_name(a.obj);
                if !a.targs.is_empty() {
                    self.type_list(&a.targs);
                } else if self.ctxt.is_none() && !a.tparams.is_empty() {
                    self.tparam_list(&a.tparams);
                }
                if self.ctxt.is_some() {
                    // An alias still being declared hashes differently later, which
                    // only costs a duplicate instance (go.dev/issue/78296).
                    if a.actual.is_some() {
                        self.typ(a.actual);
                    }
                }
            }
        }
    }

    fn interface(&mut self, t: Ty, it: &Interface) {
        let c = self.c;
        if self.ctxt.is_none() && c.comparable_type.is_some() && t == c.named(c.comparable_type).underlying {
            self.buf.push_str("interface{comparable}");
            return;
        }
        if it.implicit {
            if it.methods.is_empty() && it.embeddeds.len() == 1 {
                return self.typ(it.embeddeds[0]);
            }
            self.buf.push_str("/* implicit */ ");
        }
        self.buf.push_str("interface{");
        if self.ctxt.is_some() {
            // An interface that is not set up yet has no type set; it counts as `any`.
            if let Some(s) = it.tset.clone() {
                self.type_set(&s);
            }
        } else {
            let mut first = true;
            for m in &it.methods {
                if !std::mem::take(&mut first) {
                    self.byte(';');
                }
                let m = c.obj(*m);
                self.buf.push_str(&m.name);
                self.signature(c.sig(m.typ));
            }
            for e in &it.embeddeds {
                if !std::mem::take(&mut first) {
                    self.byte(';');
                }
                self.typ(*e);
            }
        }
        self.byte('}');
    }

    /// Only for hashing.
    fn type_set(&mut self, s: &TypeSet) {
        let c = self.c;
        let mut first = true;
        for m in &s.methods {
            if !std::mem::take(&mut first) {
                self.byte(';');
            }
            let m = c.obj(*m);
            self.buf.push_str(&m.name);
            self.signature(c.sig(m.typ));
        }
        if s.terms.is_empty() {
            self.buf.push('∅');
        } else if s.terms[0].typ.is_some() {
            let mut hashes: Vec<String> = s
                .terms
                .iter()
                .map(|t| {
                    let mut w = TypeWriter::hasher(c, self.ctxt.unwrap());
                    if t.tilde {
                        w.buf.push('~');
                    }
                    w.typ(t.typ);
                    w.buf
                })
                .collect();
            hashes.sort();
            if !first {
                self.byte(';');
            }
            self.buf.push_str(&hashes.join("|"));
        } else if s.comparable {
            // Deviation: the oracle's hash omits this, which only costs a collision.
            self.buf.push_str("comparable");
        }
    }

    pub fn type_list(&mut self, list: &[Ty]) {
        self.byte('[');
        for (i, t) in list.iter().enumerate() {
            if i > 0 {
                self.byte(',');
            }
            self.typ(*t);
        }
        self.byte(']');
    }
    fn tparam_list(&mut self, list: &[Ty]) {
        self.byte('[');
        let mut prev = Ty::NIL;
        for (i, t) in list.iter().enumerate() {
            let bound = self.c.tparam(*t).bound;
            if i > 0 {
                if bound != prev {
                    self.byte(' ');
                    self.typ(prev);
                }
                self.byte(',');
            }
            prev = bound;
            self.typ(*t);
        }
        if prev.is_some() {
            self.byte(' ');
            self.typ(prev);
        }
        self.byte(']');
    }
    fn type_name(&mut self, o: ObjId) {
        let o = self.c.obj(o);
        self.buf.push_str(&self.c.package_prefix(o.pkg, self.qf));
        self.buf.push_str(&o.name);
    }
    pub fn tuple(&mut self, vars: &[ObjId], variadic: bool) {
        self.byte('(');
        for (i, v) in vars.iter().enumerate() {
            if i > 0 {
                self.byte(',');
            }
            let v = self.c.obj(*v);
            if self.ctxt.is_none() && !v.name.is_empty() && self.param_names {
                self.buf.push_str(&v.name);
                self.byte(' ');
            }
            if variadic && i == vars.len() - 1 {
                if let Type::Slice(e) = self.c.ty(v.typ) {
                    self.buf.push_str("...");
                    self.typ(*e);
                } else {
                    // append([]byte, string...)
                    self.typ(v.typ);
                    self.buf.push_str("...");
                }
            } else {
                self.typ(v.typ);
            }
        }
        self.byte(')');
    }
    pub fn signature(&mut self, s: &Signature) {
        if !s.tparams.is_empty() {
            if self.ctxt.is_some() {
                self.tparams = s.tparams.clone();
            }
            self.tparam_list(&s.tparams);
        }
        self.tuple(&s.params, s.variadic);
        match s.results.len() {
            0 => {}
            1 if self.ctxt.is_some() || self.c.obj(s.results[0]).name.is_empty() => {
                self.byte(' ');
                self.typ(self.c.obj(s.results[0]).typ);
            }
            _ => {
                self.byte(' ');
                self.tuple(&s.results, false);
            }
        }
        if self.ctxt.is_some() && !s.tparams.is_empty() {
            self.tparams = no_types();
        }
    }
}

impl Checker {
    /// Includes the trailing dot; empty for the current package.
    pub fn package_prefix(&self, p: PkgId, qf: Qualifier) -> String {
        if p.is_nil() {
            return String::new();
        }
        let pkg = self.package(p);
        match qf {
            Qualifier::Full => format!("{}.", pkg.path),
            Qualifier::Check | Qualifier::Relative if p == self.pkg => String::new(),
            Qualifier::Relative => format!("{}.", pkg.path),
            Qualifier::Check => {
                // The path disambiguates packages of the same name (check.qualifier).
                let ambiguous = self.pkgs.iter().any(|q| q.name == pkg.name && q.path != pkg.path && !q.path.is_empty());
                if ambiguous { format!("{}.", quote(&pkg.path)) } else { format!("{}.", pkg.name) }
            }
        }
    }
    /// The type as it appears in error messages (`%s`).
    pub fn ts(&self, t: Ty) -> String {
        let mut w = TypeWriter::new(self, Qualifier::Check);
        w.typ(t);
        w.buf
    }
    /// With subscripts on type parameters, for messages naming two that look alike.
    pub fn ts_subscripts(&self, t: Ty) -> String {
        let mut w = TypeWriter::new(self, Qualifier::Check);
        w.tp_subscripts = true;
        w.typ(t);
        w.buf
    }
    /// Comma-separated types in brackets.
    pub fn types_string(&self, list: &[Ty]) -> String {
        format!("[{}]", list.iter().map(|t| self.ts(*t)).collect::<Vec<_>>().join(", "))
    }
    /// A parameter or result list in parentheses.
    pub fn tuple_string(&self, vars: &[ObjId], variadic: bool) -> String {
        let mut w = TypeWriter::new(self, Qualifier::Check);
        w.tuple(vars, variadic);
        w.buf
    }
    /// A signature without the word `func`.
    pub fn sig_string(&self, sig: Ty) -> String {
        let mut w = TypeWriter::new(self, Qualifier::Check);
        w.signature(self.sig(sig));
        w.buf
    }
    /// `pkg.F`, `(T).M` or `(*T).M` (writeFuncName).
    pub fn func_name(&self, f: ObjId) -> String {
        let o = self.obj(f);
        if let Type::Signature(s) = self.ty(o.typ) {
            if s.recv.is_some() {
                let t = self.obj(s.recv).typ;
                let recv = if matches!(self.ty(t), Type::Interface(_)) { "interface".into() } else { self.ts(t) };
                return format!("({recv}).{}", o.name);
            }
        }
        format!("{}{}", self.package_prefix(o.pkg, Qualifier::Check), o.name)
    }
    /// ObjectString
    pub fn object_string(&self, o: ObjId) -> String {
        let obj = self.obj(o);
        let mut typ = obj.typ;
        let mut s = match &obj.kind {
            ObjKind::PkgName { imported } => {
                let p = self.package(*imported);
                let path = if !p.path.is_empty() && *p.path != *obj.name { format!(" ({})", quote(&p.path)) } else { String::new() };
                return format!("package {}{path}", obj.name);
            }
            ObjKind::Const { .. } => "const".to_string(),
            ObjKind::TypeName if matches!(self.ty(typ), Type::TypeParam(_)) => "type parameter".into(),
            ObjKind::TypeName => "type".into(),
            ObjKind::Var { kind: VarKind::FieldVar, .. } => "field".into(),
            ObjKind::Var { .. } => "var".into(),
            ObjKind::Func { .. } => {
                let sig = if typ.is_some() { self.sig_string(typ) } else { String::new() };
                return format!("func {}{sig}", self.func_name(o));
            }
            ObjKind::Label { .. } => return format!("label {}", obj.name),
            ObjKind::Builtin(_) => return format!("builtin {}", obj.name),
            ObjKind::Nil => return "nil".into(),
        };
        s.push(' ');
        // Qualify package-level objects only.
        if obj.pkg.is_some() && self.package(obj.pkg).scope == obj.parent {
            s.push_str(&self.package_prefix(obj.pkg, Qualifier::Check));
        }
        s.push_str(&obj.name);
        if typ.is_nil() {
            return s;
        }
        if matches!(obj.kind, ObjKind::TypeName) {
            match self.ty(typ) {
                Type::Basic(..) => return s,
                Type::Named(n) => {
                    if !n.tparams.is_empty() {
                        let mut w = TypeWriter::new(self, Qualifier::Check);
                        w.tparam_list(&n.tparams);
                        s.push_str(&w.buf);
                    }
                    typ = n.underlying;
                }
                Type::TypeParam(p) => typ = p.bound,
                Type::Alias(a) => {
                    s.push_str(" =");
                    typ = a.from_rhs;
                }
                _ => {}
            }
        }
        format!("{s} {}", self.ts(typ))
    }
}
