//! Where the packages of other modules are: go.mod, the vendor directory and the module
//! cache. Oracle: cmd/go/internal/{modload,modfetch}.
//!
//! Since go 1.17 the go.mod file of the main module lists all modules that provide
//! packages, with the versions selected, so the files of other modules need not be read to
//! select versions. Nothing is downloaded.

use super::Module;
use std::path::{Path, PathBuf};

/// The contents of a go.mod file that matter here.
#[derive(Default, Debug)]
pub struct GoMod {
    pub path: Option<String>,
    pub go: Option<String>,
    /// Paths and versions.
    pub require: Vec<(String, String)>,
    /// Path, version or "", and by what: a path and a version, or a directory and "".
    pub replace: Vec<[String; 4]>,
}

/// The words of a line without its comment. Strings can be quoted.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut rest) = (vec![], line.trim());
    while !rest.is_empty() && !rest.starts_with("//") {
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '`'));
        let (word, after) = match quote {
            Some(q) => rest[1..].split_once(q).unwrap_or((&rest[1..], "")),
            None => rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len())),
        };
        out.push(word.to_string());
        rest = after.trim_start();
    }
    out
}

impl GoMod {
    pub fn parse(text: &str) -> GoMod {
        let (mut m, mut block) = (GoMod::default(), None::<String>);
        for line in text.lines() {
            let mut w = words(line);
            match (&block, w.first().map(String::as_str)) {
                (_, None) => continue,
                (Some(_), Some(")")) => {
                    block = None;
                    continue;
                }
                (Some(b), _) => w.insert(0, b.clone()),
                (None, _) if w.len() == 2 && w[1] == "(" => {
                    block = Some(w.swap_remove(0));
                    continue;
                }
                _ => {}
            }
            let w: Vec<&str> = w.iter().map(String::as_str).collect();
            match w[..] {
                ["module", p] => m.path = Some(p.into()),
                ["go", v] => m.go = Some(v.into()),
                ["require", p, v] => m.require.push((p.into(), v.into())),
                ["replace", p, "=>", q] => m.replace.push([p, "", q, ""].map(Into::into)),
                ["replace", p, v, "=>", q] => m.replace.push([p, v, q, ""].map(Into::into)),
                ["replace", p, "=>", q, w] => m.replace.push([p, "", q, w].map(Into::into)),
                ["replace", p, v, "=>", q, w] => m.replace.push([p, v, q, w].map(Into::into)),
                _ => {}
            }
        }
        m
    }
    /// For `Module`: files without a go line mean go 1.16.
    pub fn go_version(&self) -> String {
        format!("go{}", self.go.as_deref().unwrap_or("1.16"))
    }
}

/// The directory of the module cache.
fn cache() -> PathBuf {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    let gopath = || var("GOPATH").and_then(|p| std::env::split_paths(&p).next()).or_else(|| Some(var("HOME")?.join("go")));
    var("GOMODCACHE").or_else(|| Some(gopath()?.join("pkg/mod"))).unwrap_or_default()
}

/// module.EscapePath: file systems may not distinguish upper and lower case.
fn escape(s: &str) -> String {
    s.chars().flat_map(|c| [c.is_ascii_uppercase().then_some('!'), Some(c.to_ascii_lowercase())]).flatten().collect()
}

/// The modules other than `main` that provide packages; longer paths first, since they win.
pub fn dependencies(m: &GoMod, dir: &Path) -> Vec<Module> {
    let vendor = dir.join("vendor");
    let mut out: Vec<Module> = match std::fs::read_to_string(vendor.join("modules.txt")) {
        Ok(text) => vendored(&text, &vendor),
        Err(_) => m.require.iter().map(|(path, version)| required(m, dir, path, version)).collect(),
    };
    out.sort_by_key(|m| std::cmp::Reverse(m.path.len()));
    out
}

fn required(m: &GoMod, dir: &Path, path: &str, version: &str) -> Module {
    let of = |v: &str| m.replace.iter().find(|r| r[0] == path && r[1] == v);
    let at = |p: &str, v: &str| cache().join(format!("{}@{}", escape(p), escape(v)));
    let found = match of(version).or_else(|| of("")) {
        Some([_, _, local, v]) if v.is_empty() => dir.join(local),
        Some([_, _, p, v]) => at(p, v),
        None => at(path, version),
    };
    let go = std::fs::read_to_string(found.join("go.mod")).map(|t| GoMod::parse(&t)).unwrap_or_default();
    Module { path: path.into(), dir: found, go_version: go.go_version() }
}

/// Lines "# path version [=> ...]", each followed by "## explicit; go 1.18" if it is known.
fn vendored(text: &str, vendor: &Path) -> Vec<Module> {
    let mut out: Vec<Module> = vec![];
    for line in text.lines() {
        if let Some(l) = line.strip_prefix("# ") {
            let path = l.split_whitespace().next().unwrap_or("").to_string();
            out.push(Module { dir: vendor.join(&path), path, go_version: "go1.16".into() });
        } else if let (Some(l), Some(m)) = (line.strip_prefix("## "), out.last_mut()) {
            if let Some(v) = l.split(';').find_map(|w| w.trim().strip_prefix("go ")) {
                m.go_version = format!("go{v}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_mod() {
        let text = "// hi\nmodule \"example.com/m\" // c\n\ngo 1.21.3\n\nrequire (\n\tgo v1.2.0 // indirect\n\tb.c/D v2.0.0+incompatible\n)\n\
                    require x v1\nreplace x => ../x\nreplace (\n b.c/D v2.0.0 => e v1.0.0\n)\n";
        let m = GoMod::parse(text);
        assert_eq!((m.path.as_deref(), m.go_version().as_str()), (Some("example.com/m"), "go1.21.3"));
        assert_eq!(m.require.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["go", "b.c/D", "x"]);
        assert_eq!(m.replace, [["x", "", "../x", ""], ["b.c/D", "v2.0.0", "e", "v1.0.0"]].map(|r| r.map(String::from)));
        assert_eq!(GoMod::parse("go 1.2\n").path, None);
        assert_eq!(escape("github.com/Azure/x"), "github.com/!azure/x");
        let d = dependencies(&m, Path::new("/m"));
        assert_eq!((d[0].path.as_str(), d[2].dir.as_path()), ("b.c/D", Path::new("/m/../x")));
    }

    #[test]
    fn vendor() {
        let v = vendored("# a.b/c v1.0.0\n## explicit; go 1.20\na.b/c/d\n# e.f/g v1.1.0\ne.f/g\n", Path::new("/v"));
        assert_eq!((v[0].go_version.as_str(), v[0].dir.as_path()), ("go1.20", Path::new("/v/a.b/c")));
        assert_eq!((v.len(), v[1].go_version.as_str()), (2, "go1.16"));
    }
}
