//! The overlay adapts packages of the standard library to dyigo without copies of
//! whole files, and packages of other modules that contain assembly. For a package with
//! import path p (without vendor/):
//!
//! - a file in overlay/p is added, or replaces the original of the same name;
//! - a declaration in such a file replaces those of the same name in the
//!   originals;
//! - a function (or method) without body named original_F in such a file stands for the replaced function
//!   F, so that the new one can call it;
//! - a line "p: rules" in overlay/MANIFEST applies: "only a.go b.go" keeps
//!   just these originals, and all test files unless some are listed (whatever their build tags), "noarch" selects files as for an unknown architecture,
//!   (p can end in "/..." to include all packages below), "cgo" permits files that import "C",
//!   "string x f" declares a constant x with the contents of the file f of the
//!   distribution, in place of a file that is generated when that is built.

use dyigo_syntax::ast::{Decl, Expr, ExprKind, File};
use dyigo_syntax::hash::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Default)]
pub struct Rule {
    pub noarch: bool,
    pub cgo: bool,
    /// A package of the standard library whose assembly is assembled (design/goasm), without the tag purego.
    pub asm: bool,
    /// The name of a constant and the file with its value.
    pub string: Option<(String, String)>,
    pub only: Option<Vec<String>>,
}

#[derive(Default)]
pub struct Rules(HashMap<String, Rule>);

impl Rules {
    pub fn read(path: &Path) -> Result<Rules, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut rules = HashMap::default();
        for line in text.lines().map(|l| l.split('#').next().unwrap().trim()).filter(|l| !l.is_empty()) {
            let (pkg, words) = line.split_once(':').ok_or_else(|| format!("{}: malformed line {line:?}", path.display()))?;
            let mut rule = Rule::default();
            let mut words = words.split_whitespace();
            while let Some(w) = words.next() {
                match (w, &mut rule.only) {
                    ("noarch", None) => rule.noarch = true,
                    ("cgo", None) => rule.cgo = true,
                    ("asm", None) => rule.asm = true,
                    ("string", None) => rule.string = words.next().zip(words.next()).map(|(x, f)| (x.into(), f.into())),
                    ("only", None) => rule.only = Some(vec![]),
                    (f, Some(v)) => v.push(f.into()),
                    _ => return Err(format!("{}: unknown rule {w:?}", path.display())),
                }
            }
            rules.insert(pkg.to_string(), rule);
        }
        Ok(Rules(rules))
    }
    pub fn get(&self, pkg: &str) -> Rule {
        let ancestors = pkg.match_indices('/').map(|(i, _)| format!("{}/...", &pkg[..i]));
        self.0.get(pkg).or_else(|| ancestors.filter_map(|p| self.0.get(&p)).last()).cloned().unwrap_or_default()
    }
}

/// Names declared by overlay files; methods with their receiver type.
#[derive(Default)]
pub struct Declared {
    names: HashSet<String>,
    /// Those of functions that are replaced but stay under another name.
    kept: HashSet<String>,
}
const ORIGINAL: &str = "original_";

fn base_name(t: &Expr) -> &str {
    match &t.kind {
        ExprKind::Star(x) | ExprKind::Paren(x) | ExprKind::Index(x, _) => base_name(x),
        ExprKind::Ident(n) => n,
        _ => "",
    }
}
fn names(d: &Decl) -> Vec<String> {
    match d {
        Decl::Const(v) | Decl::Var(v) => v.names.iter().map(|n| n.name.clone()).collect(),
        Decl::Type(t) => vec![t.name.name.clone()],
        Decl::Func(f) => match &f.recv {
            Some(r) => vec![format!("{}.{}", base_name(&r.ty), f.name.name)],
            None => vec![f.name.name.clone()],
        },
    }
}

impl Declared {
    pub fn add(&mut self, f: &mut File) {
        f.decls.retain(|d| {
            let Decl::Func(x) = d else { return true };
            let Some(name) = x.name.name.strip_prefix(ORIGINAL).filter(|_| x.body.is_none()) else { return true };
            self.kept.insert(names(d)[0].replace(&*x.name.name, name));
            false
        });
        self.names.extend(f.decls.iter().flat_map(names).filter(|n| n != "init" && n != "_"));
    }
    pub fn remove_from(&self, f: &mut File) {
        if self.names.is_empty() {
            return;
        }
        for d in &mut f.decls {
            let name = names(d).pop();
            if let (Decl::Func(x), Some(n)) = (d, name) {
                if self.kept.contains(&n) {
                    x.name.name = format!("{ORIGINAL}{}", x.name.name);
                }
            }
        }
        f.decls.retain(|d| !names(d).iter().any(|n| self.names.contains(n)));
    }
}
