//! Directives against the declarations they belong to: `collectDecls`, `checkPragmas` and
//! `funcExt` of noder/writer.go, `checkEmbed` of noder/noder.go.

use crate::directives::{self, Directive, Flags};
use crate::walk::{self, Node};
use crate::{Linknames, Options};
use dyigo_syntax::ast::*;
use dyigo_syntax::{Error, Pos};
use dyigo_types2::version::as_go_version;
use dyigo_types2::{Checker, GoVersion};
use dyigo_syntax::hash::HashMap;

/// Returns the valid linknames.
pub fn check(c: &mut Checker, files: &[&'static File], o: &Options, errors: &mut Vec<Error>) -> Linknames {
    let mut linknames = Linknames::default();
    for f in files {
        let owners = owners(f);
        let imports = |path: &str| f.imports.iter().any(|i| i.path == path);
        let mut embeds_seen = vec![];
        for (pos, owner, d) in directives::parsed(f) {
            let mut err = |msg: String| errors.push(Error { pos, msg });
            match d {
                Directive::Nothing => {}
                Directive::Linkname { verb, local, remote } => linkname(c, f, &mut linknames, (verb, local, remote), o, &mut err),
                Directive::Flag(flags) => {
                    let Some(owner) = owner else { continue };
                    let allowed = match owners.get(&owner) {
                        Some(Owner::Func) => directives::FUNC,
                        None if owner == f.package.pos => directives::GO_BUILD,
                        _ => 0,
                    };
                    if flags & !allowed != 0 {
                        err("misplaced compiler directive".into());
                    }
                }
                Directive::Embed => {
                    let Some(owner) = owner else { continue };
                    let Some(Owner::Var(spec, local)) = owners.get(&owner) else {
                        err("misplaced go:embed directive".into());
                        continue;
                    };
                    // Errors about the variable are reported once.
                    if !embeds_seen.contains(&owner) {
                        embeds_seen.push(owner);
                        if let Some(msg) = embed(spec, imports("embed"), *local, o) {
                            err(msg);
                        }
                    }
                }
            }
        }
    }
    for f in files {
        for d in &f.decls {
            if let Decl::Func(d) = d {
                function(c, d, flags(f, d.pos), &linknames, o, errors);
            }
        }
    }
    linknames
}

enum Owner {
    Func,
    Var(&'static ValueSpec, bool),
    Other,
}

/// The declarations of a file by the position that the parser gives to their directives.
fn owners(f: &'static File) -> HashMap<Pos, Owner> {
    let mut out: HashMap<_, _> = f.imports.iter().map(|i| (i.pos, Owner::Other)).collect();
    walk::files(&[f], &mut |n| {
        if let Node::Decl(d, local) = n {
            match d {
                Decl::Func(d) => out.insert(d.pos, Owner::Func),
                Decl::Var(v) => out.insert(v.pos, Owner::Var(v, local)),
                Decl::Const(v) => out.insert(v.pos, Owner::Other),
                Decl::Type(t) => out.insert(t.name.pos, Owner::Other),
            };
        }
        true
    });
    out
}

/// All flags of the declaration at `pos`.
pub fn flags(f: &File, pos: Pos) -> Flags {
    let flags = directives::parsed(f).filter(|d| d.1 == Some(pos));
    flags.fold(0, |all, d| if let Directive::Flag(x) = d.2 { all | x } else { all })
}

fn allows(o: &Options, minor: u32) -> bool {
    let v = as_go_version(o.lang);
    !v.is_valid() || v >= GoVersion(1, minor)
}

fn linkname(
    c: &Checker, f: &File, all: &mut Linknames, (verb, local, remote): (&str, String, Option<String>), o: &Options,
    err: &mut dyn FnMut(String),
) {
    if !f.imports.iter().any(|i| i.path == "unsafe") {
        return err(format!("//{verb} only allowed in Go files that import \"unsafe\""));
    }
    let pkg = c.package(c.pkg);
    // Without a name, the symbol only gets accessible from other packages.
    let remote = remote.unwrap_or_else(|| format!("{}.{local}", pkg.path));
    if remote.contains('[') && remote.contains(']') {
        return err(format!("//{verb} reference of an instantiation is not allowed"));
    }
    let obj = c.scope_lookup(pkg.scope, &local);
    if obj.is_some() && (c.is_func_obj(obj) || c.is_var(obj)) {
        if all.contains_key(&obj) {
            return err(format!("duplicate //{verb} for {local}"));
        }
        all.insert(obj, remote);
    } else if allows(o, 18) {
        err(format!("//{verb} must refer to declared function or variable"));
    }
}

fn embed(v: &ValueSpec, imported: bool, local: bool, o: &Options) -> Option<String> {
    Some(if !imported {
        "go:embed requires import \"embed\" (or import _ \"embed\", if package is not used)".into()
    } else if v.names.len() > 1 {
        "go:embed cannot apply to multiple vars".into()
    } else if !v.values.is_empty() {
        "go:embed cannot apply to var with initializer".into()
    } else if local {
        "go:embed cannot apply to var inside func".into()
    } else if !allows(o, 16) {
        format!("go:embed requires go1.16 or later (-lang was set to {}; check go.mod)", o.lang)
    } else {
        return None;
    })
}

fn function(c: &Checker, d: &FuncDecl, flags: Flags, linknames: &Linknames, o: &Options, errors: &mut Vec<Error>) {
    let mut err = |msg: &str| errors.push(Error { pos: d.pos, msg: msg.into() });
    let has = |x: Flags| flags & x != 0;
    if has(directives::SYSTEMSTACK) && has(directives::NOSPLIT) {
        err("go:nosplit and go:systemstack cannot be combined");
    }
    if d.body.is_some() {
        if has(directives::NOESCAPE) {
            err("can only use //go:noescape with external func implementations");
        }
        if has(directives::UINTPTR_KEEP_ALIVE) && !has(directives::UINTPTR_ESCAPES) && !has(directives::NOSPLIT) {
            // The garbage collector does not know the arguments as pointers
            // when the stack grows.
            err("go:uintptrkeepalive requires go:nosplit");
        }
    } else if o.complete || d.name.name == "init" {
        // The target of a linkname hopefully has a body.
        if !c.info.defs.get(&d.name.pos).is_some_and(|o| linknames.contains_key(o)) {
            err("missing function body");
        }
    }
}

/// Two definitions in the package for a symbol, because of linknames (cmd/internal/obj/plist.go).
pub fn redeclared_symbols(c: &Checker, files: &[&'static File], linknames: &Linknames) -> Vec<Error> {
    let mut errors = vec![];
    if linknames.is_empty() {
        return errors;
    }
    let mut seen: HashMap<String, Pos> = HashMap::default();
    for d in files.iter().flat_map(|f| &f.decls) {
        let names = match d {
            Decl::Func(d) if d.body.is_some() && d.recv.is_none() && d.name.name != "init" => std::slice::from_ref(&d.name),
            Decl::Var(v) if !v.values.is_empty() => &v.names[..],
            _ => continue,
        };
        for n in names.iter().filter(|n| n.name != "_") {
            let link = c.info.defs.get(&n.pos).and_then(|o| linknames.get(o));
            let symbol = link.cloned().unwrap_or_else(|| format!("{}.{}", c.package(c.pkg).path, n.name));
            if let Some(other) = seen.insert(symbol.clone(), n.pos) {
                let other = c.pos_string(other);
                let msg = format!("symbol {symbol} redeclared\n\t{other}: other declaration of symbol {symbol}");
                errors.push(Error { pos: n.pos, msg });
            }
        }
    }
    errors
}
