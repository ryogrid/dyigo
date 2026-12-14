//! Port of types2/check.go: the state of a package check and its phases.

use crate::constant::Const;
use crate::store::is_exported;
use crate::types::*;
use crate::typestring::quote;
use crate::version::{as_go_version, GO1_21, GO_CURRENT};
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use dyigo_syntax::hash::HashMap;

/// The elements of a syntax list as individual nodes.
pub fn refs(list: &'static [Expr]) -> Vec<E> {
    list.iter().collect()
}

pub fn unparen(e: E) -> E {
    dyigo_syntax::parser::unparen(e)
}

/// The name, if `e` is an identifier (not parenthesized).
pub fn expr_name(e: E) -> Option<&'static str> {
    match &e.kind {
        ExprKind::Ident(n) => Some(n),
        _ => None,
    }
}

/// A node that is not in the source. All of them share an id that the parser
/// never hands out, so recorded facts about them are meaningless but harmless.
pub fn synthetic_expr(pos: Pos, kind: ExprKind) -> E {
    Box::leak(Box::new(Expr { id: ExprId::MAX, pos, op: pos, end: pos, kind }))
}

/// Detects objects with the same Id (`objset`).
#[derive(Default)]
pub struct ObjSet(HashMap<String, ObjId>);

impl ObjSet {
    /// Returns an object of the same Id that is already present, or NIL after inserting `o`.
    pub fn insert(&mut self, c: &Checker, o: ObjId) -> ObjId {
        match self.0.entry(c.obj_id(o)) {
            std::collections::hash_map::Entry::Occupied(e) => *e.get(),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(o);
                ObjId::NIL
            }
        }
    }
}

/// The minimum version implied by the `//go:build` lines before the package clause.
fn file_version(file: &File) -> GoVersion {
    let lines = file.directives.iter().filter(|d| d.pos < file.package.pos);
    // The last well-formed line counts.
    match lines.filter_map(|d| build_version(&d.text)).last() {
        Some(minor) if minor >= 0 => GoVersion(1, minor as u32),
        _ => GoVersion::default(),
    }
}

/// `constraint.GoVersion(constraint.Parse(line))`: N for go1.N, -1 if no version
/// is implied, `None` if the line is malformed.
fn build_version(line: &str) -> Option<i64> {
    let text = line.trim().strip_prefix("//go:build")?;
    if !text.is_empty() && !text.starts_with(char::is_whitespace) {
        return None;
    }
    let mut toks = vec![];
    let mut rest = text.trim();
    while !rest.is_empty() {
        let n = if rest.starts_with("&&") || rest.starts_with("||") {
            2
        } else if rest.starts_with(['(', ')', '!']) {
            1
        } else {
            let tag = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
            rest.find(|c| !tag(c)).unwrap_or(rest.len())
        };
        if n == 0 {
            return None;
        }
        toks.push(&rest[..n]);
        rest = rest[n..].trim_start_matches([' ', '\t']);
    }
    let mut p = BuildExpr { toks, i: 0 };
    let (min, _) = p.or()?;
    (p.i == p.toks.len()).then_some(min)
}

/// Evaluates to the versions implied by the expression and by its negation.
struct BuildExpr<'a> {
    toks: Vec<&'a str>,
    i: usize,
}

impl BuildExpr<'_> {
    fn got(&mut self, t: &str) -> bool {
        let g = self.toks.get(self.i) == Some(&t);
        self.i += g as usize;
        g
    }
    fn or(&mut self) -> Option<(i64, i64)> {
        let mut x = self.and()?;
        while self.got("||") {
            let y = self.and()?;
            x = (x.0.min(y.0), x.1.max(y.1));
        }
        Some(x)
    }
    fn and(&mut self) -> Option<(i64, i64)> {
        let mut x = self.not()?;
        while self.got("&&") {
            let y = self.not()?;
            x = (x.0.max(y.0), x.1.min(y.1));
        }
        Some(x)
    }
    fn not(&mut self) -> Option<(i64, i64)> {
        if self.got("!") {
            // Double negation is an error, which atom reports.
            return self.atom().map(|(x, y)| (y, x));
        }
        self.atom()
    }
    fn atom(&mut self) -> Option<(i64, i64)> {
        if self.got("(") {
            let x = self.or()?;
            return self.got(")").then_some(x);
        }
        let t = *self.toks.get(self.i)?;
        if matches!(t, ")" | "!" | "&&" | "||") {
            return None;
        }
        self.i += 1;
        let v = if t == "go1" { 0 } else { t.strip_prefix("go1.").and_then(|v| v.parse().ok()).unwrap_or(-1) };
        Some((v, -1))
    }
}

impl Checker {
    pub fn lookup_scope(&self, name: &str) -> (ScopeId, ObjId) {
        self.env_lookup_scope(name)
    }
    pub fn lookup(&self, name: &str) -> ObjId {
        self.env_lookup(name)
    }

    /// Adds the dependency of the current package-level declaration, if any, on `to`.
    pub fn add_decl_dep(&mut self, to: ObjId) {
        let from = self.env.decl;
        if from.is_nil() || !self.obj_map.contains_key(&to) {
            return;
        }
        let Some(d) = self.obj_map.get_mut(&from) else { return };
        d.deps.insert(to);
        // The variables of `var a, b = f()` share their dependencies.
        if d.lhs.len() > 1 {
            for v in d.lhs.clone() {
                if let Some(d) = self.obj_map.get_mut(&v) {
                    d.deps.insert(to);
                }
            }
        }
    }

    /// `val` is ignored unless `mode` is `Constant`.
    pub fn remember_untyped(&mut self, e: E, lhs: bool, mode: Mode, typ: Ty, val: &Const) {
        let val = (mode == Mode::Constant).then(|| val.clone());
        self.untyped.insert(e.id, ExprInfo { is_lhs: lhs, mode, typ, val, expr: e });
    }

    /// Marks `obj` as being declared (grey).
    pub fn push(&mut self, obj: ObjId) {
        self.obj_path_idx.insert(obj, self.obj_path.len());
        self.obj_path.push(obj);
    }
    pub fn pop(&mut self) {
        if let Some(obj) = self.obj_path.pop() {
            self.obj_path_idx.remove(&obj);
        }
    }

    /// Position as printed inside messages.
    pub fn pos_string(&self, pos: Pos) -> String {
        self.source.borrow().position(pos).to_string()
    }
    /// `Package.String`
    pub fn package_string(&self, p: PkgId) -> String {
        let p = self.package(p);
        format!("package {} ({})", p.name, quote(&p.path))
    }
    /// Records a fact that has no constant value.
    pub fn record_type(&mut self, e: E, mode: Mode, typ: Ty) {
        self.record_type_and_value(e, mode, typ, &Const::Unknown);
    }
    /// `recordDef` for identifiers that are expressions.
    pub fn record_def_at(&mut self, pos: Pos, obj: ObjId) {
        self.info.defs.insert(pos, obj);
    }
    /// `recordUse` for identifiers that are expressions.
    pub fn record_use_at(&mut self, pos: Pos, obj: ObjId) {
        self.info.uses.insert(pos, obj);
    }
    pub fn is_exported_obj(&self, o: ObjId) -> bool {
        is_exported(&self.obj(o).name)
    }

    /// Resets the state of the previous package, and determines the package
    /// name, the files belonging to it, and their versions.
    fn init_files(&mut self, files: &[&'static File]) {
        self.had_error = false;
        self.obj_map.clear();
        self.obj_list.clear();
        self.files.clear();
        self.versions.clear();
        self.imports.clear();
        self.dot_import_map.clear();
        self.methods.clear();
        self.untyped.clear();
        self.delayed.clear();
        self.obj_path.clear();
        self.obj_path_idx.clear();
        self.cleaners.clear();
        self.used_vars.clear();
        self.used_pkg_names.clear();
        self.broken_aliases.clear();
        self.union_type_sets.clear();
        self.mono = Default::default();
        self.env = Env::default();
        self.init_order.clear();

        for &file in files {
            let name = &file.package.name;
            if self.package(self.pkg).name.is_empty() {
                if name != "_" {
                    self.pkgs[self.pkg.0 as usize].name = name.clone();
                } else {
                    self.error(file.package.pos, "invalid package name _");
                }
            } else if self.package(self.pkg).name != *name {
                let want = &self.package(self.pkg).name;
                let msg = format!("package {name}; expected package {want}");
                self.error(file.pos, msg);
                continue; // ignore this file
            }
            self.files.push(file);
        }

        let pkg_version = as_go_version(&self.conf.go_version);
        if pkg_version.is_valid() && pkg_version > GO_CURRENT {
            if let Some(f) = files.first() {
                let (v, cur) = (pkg_version, GO_CURRENT);
                let msg = format!(
                    "package requires newer Go version go{}.{} (application built with go{}.{})",
                    v.0, v.1, cur.0, cur.1
                );
                self.error(f.pos, msg);
            }
        }

        for file in self.files.clone() {
            let mut v = pkg_version;
            let fv = file_version(file);
            if fv.is_valid() {
                // Build lines may select versions since Go 1.21, also older than
                // that of the package, but not older than 1.21.
                v = fv.max(GO1_21);
                if fv > GO_CURRENT {
                    self.error(file.package.pos, format!("file requires newer Go version go{}.{}", fv.0, fv.1));
                }
            }
            self.versions.insert(file.pos, v);
        }
    }

    /// Errors are reported as a side effect and do not stop the check, so that
    /// well-formed syntax is annotated even in packages with errors.
    fn check_files(&mut self, files: &[&'static File]) {
        self.init_files(files);
        self.collect_objects();
        self.sort_objects();
        self.direct_cycles();
        self.package_objects();
        self.process_delayed(0); // including all function bodies
        self.cleanup();
        self.init_order();
        if !self.conf.disable_unused_import_check {
            self.unused_imports();
        }
        self.record_untyped();
        if !self.had_error {
            self.monomorph();
        }
        let version = self.conf.go_version.clone();
        let p = &mut self.pkgs[self.pkg.0 as usize];
        p.go_version = version;
        p.complete = true;
    }

    /// Runs the actions pushed since `delayed` had length `top`, including those
    /// they push themselves.
    pub fn process_delayed(&mut self, top: usize) {
        let saved = self.env.version;
        let mut i = top;
        while i < self.delayed.len() {
            let (version, f) = std::mem::replace(&mut self.delayed[i], (GoVersion::default(), Box::new(|_| {})));
            self.env.version = version; // the version where the action was captured
            f(self);
            i += 1;
        }
        self.delayed.truncate(top);
        self.env.version = saved;
    }

    /// Finishes the types collected by `needs_cleanup`.
    fn cleanup(&mut self) {
        // Cleaning up a named type may add more.
        let mut i = 0;
        while i < self.cleaners.len() {
            let t = self.cleaners[i];
            match self.ty(t) {
                Type::Named(_) => self.named_cleanup(t),
                Type::TypeParam(_) => self.tparam_cleanup(t),
                Type::Interface(_) => self.iface_cleanup(t),
                Type::Alias(_) => self.alias_cleanup(t),
                x => panic!("type without cleanup: {x:?}"),
            }
            i += 1;
        }
        self.cleaners.clear();
    }

    /// The identifier of the type or function instantiated in `expr`.
    pub fn instantiated_ident(&mut self, expr: E) -> &'static Ident {
        let x = if let ExprKind::Index(x, _) = &expr.kind { x } else { expr };
        match &x.kind {
            ExprKind::Ident(name) => Box::leak(Box::new(Ident { pos: x.pos, name: name.clone() })),
            ExprKind::Selector(_, sel) => sel,
            _ => panic!("instantiated ident not found: {}", self.es(expr)),
        }
    }

    /// Checks one package whose imports are already in `pkg_map`. Errors go to `self.errors`.
    pub fn check_package(&mut self, path: &str, files: Vec<&'static File>) -> Checked {
        self.pkg = self.new_package(path, "");
        self.check_files(&files);
        self.pkg_map.insert(path.to_string(), self.pkg);
        Checked { pkg: self.pkg, init_order: std::mem::take(&mut self.init_order) }
    }
}

#[cfg(test)]
mod tests {
    use super::build_version;

    #[test]
    fn versions_of_build_lines() {
        for (line, want) in [
            ("//go:build linux && go1.22", Some(22)),
            ("//go:build (linux && go1.22) || (windows && go1.20)", Some(20)),
            ("//go:build linux", Some(-1)),
            ("//go:build linux || (windows && go1.22)", Some(-1)),
            ("//go:build !go1.22", Some(-1)),
            ("//go:build !(!go1.22)", Some(22)),
            ("//go:build !(linux || !go1.22)", Some(22)),
            ("//go:build (linux && !linux && go1.20) || go1.21", Some(20)),
            ("//go:build go1", Some(0)),
            ("//go:build !!go1.22", None),
            ("//go:build (go1.22", None),
            ("//go:build go1.22 linux", None),
            ("//go:build", None),
            ("//go:buildx go1.22", None),
        ] {
            assert_eq!(build_version(line), want, "{line}");
        }
    }
}
