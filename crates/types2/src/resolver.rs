//! Port of types2/resolver.go: package-level declarations, imports and the
//! association of methods with their receiver base types.

use crate::check::{expr_name, refs, unparen};
use crate::constant::Const;
use crate::errors::ErrorDesc;
use crate::store::is_exported;
use crate::types::*;
use crate::typestring::quote;
use crate::version::{GO1_18, GO1_27};
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use dyigo_syntax::hash::HashSet;

/// A method with a valid receiver and a non-blank name.
struct MethodInfo {
    obj: ObjId,
    ptr: bool,
    /// Receiver type name.
    recv: &'static str,
}

fn validate_import_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("empty string".into());
    }
    const ILLEGAL: &str = "!\"#$%&'()*,:;<=>?[\\]^{|}`\u{FFFD}";
    match path.chars().find(|&c| c.is_control() || c.is_whitespace() || ILLEGAL.contains(c)) {
        Some(c) if c.is_control() || (c.is_whitespace() && c != ' ') => Err(format!("invalid character U+{:04X}", c as u32)),
        Some(c) => Err(format!("invalid character U+{:04X} '{c}'", c as u32)),
        None => Ok(()),
    }
}

impl Checker {
    /// Checks that a const or var declaration has as many values as names.
    pub fn arity(&mut self, pos: Pos, names: &'static [Ident], inits: &[E], const_decl: bool, inherited: bool) {
        let (l, r) = (names.len(), inits.len());
        if l < r {
            let n = inits[l];
            if inherited {
                self.error(pos, format!("extra init expr at {}", self.pos_string(n.pos)));
            } else {
                self.error(n.start(), format!("extra init expr {}", self.es(n)));
            }
        } else if l > r && (const_decl || r != 1) {
            // A single value may be a call with several results.
            let n = &names[r];
            self.error(n.pos, format!("missing init expr for {}", n.name));
        }
    }

    /// Declares a package-level object other than a function.
    fn declare_pkg_obj(&mut self, ident: &'static Ident, obj: ObjId, d: DeclInfo) {
        if ident.name == "init" {
            self.error(ident.pos, "cannot declare init - must be func");
            return;
        }
        if ident.name == "main" && self.package(self.pkg).name == "main" {
            self.error(ident.pos, "cannot declare main - must be func");
            return;
        }
        let scope = self.package(self.pkg).scope;
        self.declare(scope, Some(ident), obj, 0);
        self.add_to_obj_map(obj, d);
    }

    fn add_to_obj_map(&mut self, obj: ObjId, d: DeclInfo) {
        self.obj_map.insert(obj, d);
        self.obj_mut(obj).order = self.obj_map.len() as u32;
    }

    /// The package imported as `path`, which is a fake one after an error. NIL
    /// for an incomplete package.
    fn import_package(&mut self, pos: Pos, path: &str) -> PkgId {
        let reason = self.import_errors.get(path).cloned();
        let path1 = self.import_map.get(path).map_or(path, |p| p);
        if let (Some(&imp), None) = (self.pkg_map.get(path1), &reason) {
            let p = self.package(imp);
            return if p.complete || p.fake { imp } else { PkgId::NIL };
        }
        // A failed import is reported once per package.
        let imports = &self.package(self.pkg).imports;
        if let Some(&imp) = imports.iter().find(|&&p| self.package(p).fake && self.package(p).path == path) {
            return imp;
        }
        let name = if path == "C" && self.conf.fake_import_c {
            "C"
        } else {
            self.error(pos, format!("could not import {path} ({})", reason.as_deref().unwrap_or("package not found")));
            // Guess a sensible package name.
            let p = path.strip_suffix('/').unwrap_or(path);
            p.rsplit('/').next().unwrap_or(p)
        };
        let imp = self.new_package(path, name);
        self.pkgs[imp.0 as usize].fake = true; // avoid follow-up lookup failures
        imp
    }

    /// Collects all file and package objects and inserts them into their scopes.
    pub fn collect_objects(&mut self) {
        let pkg_scope = self.package(self.pkg).scope;
        let mut methods = vec![];
        let mut file_scopes = vec![];
        for file in self.files.clone() {
            self.env.version = self.versions[&file.pos];
            // The package identifier has no object.
            self.record_def(&file.package, ObjId::NIL);
            let file_scope = self.new_scope(pkg_scope, file.pos, 0);
            file_scopes.push(file_scope);
            for s in &file.imports {
                self.collect_import(file_scope, s);
            }
            for decl in &file.decls {
                self.collect_decl(file_scope, decl, &mut methods);
            }
        }

        // Objects in package and file scopes must have different names.
        for scope in file_scopes {
            for (name, obj) in self.scope(scope).elems.clone() {
                let alt = self.scope_lookup(pkg_scope, &name);
                if alt.is_nil() {
                    continue;
                }
                let mut err = ErrorDesc::new();
                let (how, p) = match self.obj(obj).kind {
                    ObjKind::PkgName { imported } => ("import", imported),
                    _ => ("dot-import", self.obj(obj).pkg),
                };
                err.addf(self.obj(alt).pos, format!("{name} already declared through {how} of {}", self.package_string(p)));
                self.add_alt_decl(&mut err, obj);
                self.report(err);
            }
        }

        // With all package scope objects known, associate methods with receiver
        // base types. Those with an invalid receiver are checked like functions.
        for m in methods {
            let (ptr, base) = self.resolve_base_type_name(m.ptr, m.recv);
            if base.is_some() {
                if let ObjKind::Func { has_ptr_recv, .. } = &mut self.obj_mut(m.obj).kind {
                    *has_ptr_recv = ptr;
                }
                self.methods.entry(base).or_default().push(m.obj);
            }
        }
    }

    fn collect_import(&mut self, file_scope: ScopeId, s: &'static Import) {
        let path = &s.path;
        if let Err(err) = validate_import_path(path) {
            self.error(s.pos, format!("invalid import path ({err})"));
            return;
        }
        let imp = self.import_package(s.pos, path);
        if imp.is_nil() {
            return;
        }
        // A local name overrides the imported package name.
        let mut name = self.package(imp).name.clone();
        if let Some(local) = &s.name {
            name = local.name.clone();
            if path == "C" {
                self.error(local.pos, "cannot rename import \"C\"");
                return;
            }
        }
        if name == "init" {
            self.error(s.pos, "cannot import package as init - init must be a func");
            return;
        }
        if !self.package(self.pkg).imports.contains(&imp) {
            self.pkgs[self.pkg.0 as usize].imports.push(imp);
        }

        let pkg_name = self.new_obj(ObjKind::PkgName { imported: imp }, s.pos, self.pkg, &name, INVALID);
        match &s.name {
            Some(local) => self.record_def(local, pkg_name), // the dot represents the package
            None => self.record_implicit(s.pos, pkg_name),
        }
        if self.package(imp).fake {
            self.used_pkg_names.insert(pkg_name);
        }
        self.imports.push(pkg_name);

        if name != "." {
            self.declare(file_scope, None, pkg_name, 0);
            return;
        }
        // Merge the exported objects into the file scope. `declare` is not
        // used because it would modify the objects.
        for (name, obj) in self.scope(self.package(imp).scope).elems.clone() {
            if !is_exported(&name) {
                continue;
            }
            let alt = self.scope_lookup(file_scope, &name);
            if alt.is_some() {
                let mut err = ErrorDesc::new();
                err.addf(s.pos, format!("{name} redeclared in this block"));
                self.add_alt_decl(&mut err, alt);
                self.report(err);
            } else {
                self.scope_mut(file_scope).elems.insert(name.clone(), obj);
                self.dot_import_map.insert((file_scope, name), pkg_name);
            }
        }
    }

    fn collect_decl(&mut self, file: ScopeId, decl: &'static Decl, methods: &mut Vec<MethodInfo>) {
        let pkg = self.pkg;
        let info = DeclInfo { file, version: self.env.version, ..DeclInfo::default() };
        match decl {
            Decl::Const(s) => {
                let values = refs(&s.values);
                for (i, name) in s.names.iter().enumerate() {
                    let kind = ObjKind::Const { val: Some(Const::int(s.iota.into())) };
                    let obj = self.new_obj(kind, name.pos, pkg, &name.name, Ty::NIL);
                    let d = DeclInfo { vtyp: s.ty.as_ref(), init: values.get(i).copied(), inherited: s.inherited, ..info.clone() };
                    self.declare_pkg_obj(name, obj, d);
                }
                // Constants must always have values.
                self.arity(s.pos, &s.names, &values, true, s.inherited);
            }
            Decl::Var(s) => {
                let values = refs(&s.values);
                let new = |name: &Ident| self.new_var(VarKind::PackageVar, name.pos, pkg, &name.name, Ty::NIL);
                let objs: Vec<ObjId> = s.names.iter().map(new).collect();
                // With at most one value, all variables depend on the same initializer.
                let shared = values.len() <= 1;
                for (i, (name, &obj)) in s.names.iter().zip(&objs).enumerate() {
                    let mut d = DeclInfo { vtyp: s.ty.as_ref(), init: values.get(i).copied(), ..info.clone() };
                    if shared {
                        d.lhs = objs.clone();
                        d.init = values.first().copied();
                    }
                    self.declare_pkg_obj(name, obj, d);
                }
                // Without a type there must be values.
                if s.ty.is_none() || !values.is_empty() {
                    self.arity(s.pos, &s.names, &values, false, false);
                }
            }
            Decl::Type(s) => {
                let obj = self.new_type_name(s.name.pos, pkg, &s.name.name, Ty::NIL);
                self.declare_pkg_obj(&s.name, obj, DeclInfo { tdecl: Some(s), ..info });
            }
            Decl::Func(s) => {
                let name = s.name.name.as_str();
                let obj = self.new_func(s.name.pos, pkg, name, Ty::NIL); // signature set later
                let tparam0 = s.tparams.first().map(|p| p.name.pos);
                let pkg_scope = self.package(pkg).scope;
                if let Some(recv) = &s.recv {
                    let (ptr, base, _) = self.unpack_recv(&recv.ty, false);
                    // Methods named _ are never found. They are still checked
                    // with all other functions, as are those without base type.
                    if let (Some(recv), true) = (expr_name(base), name != "_") {
                        methods.push(MethodInfo { obj, ptr, recv });
                    }
                    if let Some(pos) = tparam0 {
                        self.verify_version(pos, GO1_27, "generic method");
                    }
                    self.record_def(&s.name, obj);
                } else {
                    if name == "init" || name == "main" && self.package(pkg).name == "main" {
                        if let Some(pos) = tparam0 {
                            self.soft_error(pos, format!("func {name} must have no type parameters"));
                        }
                        if !s.sig.params.is_empty() || !s.sig.results.is_empty() {
                            self.soft_error(s.name.pos, format!("func {name} must have no arguments and no return values"));
                        }
                    } else if let Some(pos) = tparam0 {
                        self.verify_version(pos, GO1_18, "type parameter");
                    }
                    // Functions named init are invisible.
                    if name == "init" {
                        self.obj_mut(obj).parent = pkg_scope;
                        self.record_def(&s.name, obj);
                        if s.body.is_none() {
                            self.soft_error(s.name.pos, "func init must have a body");
                        }
                    } else {
                        self.declare(pkg_scope, Some(&s.name), obj, 0);
                    }
                }
                // Methods are in the map too, although they are not package-level objects.
                self.add_to_obj_map(obj, DeclInfo { fdecl: Some(s), ..info });
            }
        }
    }

    /// Lists the package-level objects in source order.
    pub fn sort_objects(&mut self) {
        let mut list: Vec<ObjId> = self.obj_map.keys().copied().collect();
        list.sort_by_key(|o| self.obj(*o).order);
        self.obj_list = list;
    }

    /// Splits a receiver type such as `*T[A, _]` into (is pointer, T, type
    /// parameters). The last are only unpacked on request. T may be any
    /// expression in erroneous programs.
    pub fn unpack_recv(&mut self, rtyp: E, unpack_params: bool) -> (bool, E, Vec<(E, &'static Ident)>) {
        let mut base = unparen(rtyp);
        let mut ptr = false;
        if let ExprKind::Star(x) = &base.kind {
            ptr = true;
            base = unparen(x);
        }
        let mut tparams = vec![];
        if let ExprKind::Index(x, args) = &base.kind {
            base = x;
            if unpack_params {
                for arg in args {
                    let name = match &arg.kind {
                        ExprKind::Ident(n) => n.clone(),
                        ExprKind::Bad => "_".into(),
                        _ => {
                            self.error(arg.start(), format!("receiver type parameter {} must be an identifier", self.es(arg)));
                            "_".into()
                        }
                    };
                    let ident: &'static Ident = Box::leak(Box::new(Ident { pos: arg.pos, name }));
                    tparams.push((arg, ident));
                }
            }
        }
        (ptr, base, tparams)
    }

    /// Follows non-generic aliases from `name` to a defined type in package
    /// scope, with at most one pointer indirection in total. Returns whether
    /// there was one, and the type name or NIL.
    fn resolve_base_type_name(&mut self, mut ptr: bool, name: &'static str) -> (bool, ObjId) {
        let scope = self.package(self.pkg).scope;
        let mut seen = HashSet::default();
        let mut name = Some(name);
        while let Some(n) = name {
            // Dot-imported objects are not in the package scope.
            let obj = self.scope_lookup(scope, n);
            if !self.is_type_name(obj) || !seen.insert(obj) {
                break;
            }
            let Some(tdecl) = self.obj_map.get(&obj).and_then(|d| d.tdecl) else { break };
            if !tdecl.alias {
                return (ptr, obj);
            }
            if !tdecl.tparams.is_empty() {
                break;
            }
            let mut typ = unparen(&tdecl.ty);
            if let ExprKind::Star(x) = &typ.kind {
                if ptr {
                    break;
                }
                ptr = true;
                typ = unparen(x);
            }
            name = expr_name(typ);
        }
        (false, ObjId::NIL)
    }

    /// Checks all package objects, but not function bodies.
    pub fn package_objects(&mut self) {
        // Defined types go first, then aliases, then the rest. This avoids most
        // situations where the type of an alias is needed before it is known.
        let (mut aliases, mut others) = (vec![], vec![]);
        for obj in self.obj_list.clone() {
            match self.obj_map[&obj].tdecl {
                Some(t) if t.alias => aliases.push(obj),
                Some(_) => self.obj_decl(obj),
                None => others.push(obj),
            }
        }
        for obj in aliases.into_iter().chain(others) {
            self.obj_decl(obj);
        }
        // Methods left over have no valid base type, which was reported.
        self.methods.clear();
    }

    pub fn unused_imports(&mut self) {
        // Without function bodies, uses are likely missing.
        if self.conf.ignore_func_bodies {
            return;
        }
        for obj in self.imports.clone() {
            if *self.obj(obj).name != *"_" && !self.used_pkg_names.contains(&obj) {
                self.error_unused_pkg(obj);
            }
        }
    }

    fn error_unused_pkg(&mut self, obj: ObjId) {
        let o = self.obj(obj);
        let ObjKind::PkgName { imported } = o.kind else { return };
        let path = &self.package(imported).path;
        let elem = path.rsplit('/').next().unwrap_or(path);
        // Mention a name that differs from the last path element.
        let msg = if o.name.is_empty() || *o.name == *"." || *o.name == *elem {
            format!("{} imported and not used", quote(path))
        } else {
            format!("{} imported as {} and not used", quote(path), o.name)
        };
        self.soft_error(o.pos, msg);
    }
}
