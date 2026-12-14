//! The compile-time checks that cmd/compile makes outside of types2: directives
//! and linknames, what its parts cannot compile, and limits of sizes.
//!
//! The oracle stops between phases if there are errors. Callers do the same:
//! `directives` belongs to the parser, whose errors other than syntax errors are
//! reported together with those of the type checker; `check` is for a package
//! without errors.

mod decls;
mod directives;
mod frames;
mod notinheap;
mod sizes;
mod types;
mod walk;

pub use directives::{directives, embed_patterns};

use dyigo_syntax::ast::File;
use dyigo_syntax::Error;
use dyigo_types2::typestring::quote;
use dyigo_types2::{Checker, ObjId, Ty};
use dyigo_syntax::hash::HashMap;

pub struct Options<'a> {
    /// The language version of the package, e.g. "go1.27".
    pub lang: &'a str,
    /// All functions must have bodies.
    pub complete: bool,
}

/// Checks the package that `c` checked last.
pub fn check(c: &mut Checker, files: &[&'static File], o: &Options) -> Vec<Error> {
    for phase in [types::interface_cycles, types::type_arguments, types::declared_types] {
        let errors = phase(c, files);
        if !errors.is_empty() {
            return errors;
        }
    }
    let mut errors = vec![];
    let linknames = decls::check(c, files, o, &mut errors);
    errors.extend(sizes::check(c, files));
    if !errors.is_empty() {
        return errors;
    }
    errors.extend(decls::redeclared_symbols(c, files, &linknames));
    errors.extend(notinheap::check(c, files));
    errors.extend(frames::check(c, files));
    errors
}

/// Symbols given by linkname directives.
type Linknames = HashMap<ObjId, String>;

/// Why the package named `pkg` cannot import `path`, whether or not there is
/// such a package (`resolveImportPath` and `openPackage` of noder/import.go).
pub fn import_error(path: &str, pkg: &str) -> Option<String> {
    if path == "main" {
        return Some("cannot import \"main\"".into());
    }
    if path == pkg {
        return Some(format!("import {} while compiling that package (import cycle)", quote(path)));
    }
    if path.starts_with('/') {
        return Some("import path cannot be absolute path".into());
    }
    let local = matches!(path, "." | "..") || path.starts_with("./") || path.starts_with("../");
    let clean = clean(path);
    (!local && clean != path).then(|| format!("non-canonical import path {} (should be {})", quote(path), quote(&clean)))
}

/// path.Clean for relative paths.
fn clean(path: &str) -> String {
    let mut parts: Vec<&str> = vec![];
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => drop(parts.pop()),
            p => parts.push(p),
        }
    }
    if parts.is_empty() { ".".into() } else { parts.join("/") }
}

/// Does the type contain the marker type of values that Go must not allocate
/// (`isNotInHeap` of noder/helpers.go)?
fn is_not_in_heap(c: &mut Checker, t: Ty) -> bool {
    use dyigo_types2::Type;
    let t = c.unalias(t);
    if let Type::Named(_) = c.ty(t) {
        let o = c.obj(c.named_obj(t));
        if &*o.name == "nih" && c.package(o.pkg).path == "internal/runtime/sys" {
            return true;
        }
    }
    let u = c.underlying(t);
    match c.ty(u) {
        Type::Array { elem, .. } => {
            let elem = *elem;
            is_not_in_heap(c, elem)
        }
        Type::Struct { fields, .. } => fields.clone().iter().any(|f| is_not_in_heap(c, c.obj_type(*f))),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::import_error;

    #[test]
    fn import_paths() {
        for ok in ["a/b", "./x", "../x//y", "a..b/c"] {
            assert_eq!(import_error(ok, "p"), None, "{ok}");
        }
        let e = |p: &str| import_error(p, "p").unwrap();
        assert_eq!(e("unicode//utf8"), "non-canonical import path \"unicode//utf8\" (should be \"unicode/utf8\")");
        assert_eq!(e("a/../b/"), "non-canonical import path \"a/../b/\" (should be \"b\")");
        assert_eq!(e("/a"), "import path cannot be absolute path");
        assert_eq!(e("p"), "import \"p\" while compiling that package (import cycle)");
        assert_eq!(e("main"), "cannot import \"main\"");
    }
}
