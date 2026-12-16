//! The packages that patterns on the command line denote.
//! Oracle: cmd/go/internal/modload/search.go, cmd/internal/pkgpattern.

use super::*;

impl Loader {
    /// The import paths and directories of the packages that the arguments denote: "std",
    /// import paths and directories, possibly with "..." for any string.
    pub fn packages(&self, args: &[String], cwd: &Path) -> Result<Vec<(String, PathBuf)>, String> {
        let std = self.goroot.join("src").canonicalize().map_err(|e| format!("{}: {e}", self.goroot.display()))?;
        let mut out: Vec<(String, PathBuf)> = vec![];
        for arg in args {
            let local = arg.starts_with(['.', '/']);
            // What precedes the wildcard is a directory or the beginning of a name.
            // `go` cleans import paths given on the command line: "a/b/" is "a/b".
            let pattern = if local { self.path_of(arg, cwd, &std)? } else { arg.trim_end_matches('/').to_string() };
            let mut found = vec![];
            if arg == "std" || pattern.contains("...") {
                let matches = |name: &str| name != "builtin" && if arg == "std" { !is_cmd(name) } else { match_pattern(&pattern, name) };
                self.walk(&std, "", false, &matches, &mut found);
                if let Some(m) = self.module.as_ref().filter(|m| m.dir != std) {
                    self.walk(&m.dir, &m.path, true, &matches, &mut found);
                }
                if found.is_empty() {
                    eprintln!("dyigo: warning: {arg:?} matched no packages");
                }
                found.sort();
            } else {
                let Found { path, source: Source::Dir(dir), .. } = self.find(&pattern, None)? else {
                    return Err(format!("{arg} is not a directory"));
                };
                found.push((path, dir.canonicalize().unwrap_or(dir)));
            }
            found.retain(|f| !out.contains(f));
            out.extend(found);
        }
        Ok(out)
    }

    /// The import path, or pattern of import paths, for a directory.
    fn path_of(&self, arg: &str, cwd: &Path, std: &Path) -> Result<String, String> {
        let mut dir = PathBuf::new();
        for c in cwd.join(arg).components() {
            match c {
                std::path::Component::ParentDir => drop(dir.pop()),
                std::path::Component::CurDir => {}
                c => dir.push(c),
            }
        }
        let text = |p: &Path| p.to_str().map(String::from).ok_or_else(|| format!("{arg}: not UTF-8"));
        if let Ok(rel) = dir.strip_prefix(std) {
            return text(rel);
        }
        match self.module.as_ref().and_then(|m| Some((m, dir.strip_prefix(&m.dir).ok()?))) {
            Some((m, rel)) if rel.as_os_str().is_empty() => Ok(m.path.clone()),
            Some((m, rel)) => Ok(format!("{}/{}", m.path, text(rel)?)),
            None => Err(format!("directory {arg} is neither in the main module nor in the standard library")),
        }
    }

    fn walk(&self, dir: &Path, name: &str, module: bool, matches: &dyn Fn(&str) -> bool, out: &mut Vec<(String, PathBuf)>) {
        if !name.is_empty() && matches(name) && self.has_go_files(dir, module) {
            out.push((name.into(), dir.into()));
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (path, file_name) = (e.path(), e.file_name());
            let Some(elem) = file_name.to_str().filter(|n| !n.starts_with(['.', '_']) && *n != "testdata") else { continue };
            // Symbolic links are not followed; other modules are not part of this one.
            if !e.file_type().is_ok_and(|t| t.is_dir()) || module && (elem == "vendor" || path.join("go.mod").exists()) {
                continue;
            }
            let sub = if name.is_empty() { elem.into() } else { format!("{name}/{elem}") };
            let cgo = sub == "runtime/cgo" && !self.tags.contains("cgo");
            if !cgo && (module || sub != "cmd" || matches("cmd/x")) {
                self.walk(&path, &sub, module, matches, out);
            }
        }
    }

    fn has_go_files(&self, dir: &Path, module: bool) -> bool {
        let mut tags = self.tags.clone();
        if module && self.cgo.is_some() {
            tags.set("cgo", true);
        }
        self.list(dir, None).is_ok_and(|files| {
            files.iter().any(|(name, path)| {
                name.ends_with(".go")
                    && !name.starts_with(['_', '.'])
                    && tags.match_name(name)
                    && std::fs::read(path).is_ok_and(|src| tags.match_header(&src).unwrap_or(true))
            })
        })
    }
}

fn is_cmd(name: &str) -> bool {
    name == "cmd" || name.starts_with("cmd/")
}

/// pkgpattern.MatchPattern: a final "/..." also matches nothing, and wildcards do not match
/// the element "vendor" of a vendored package.
fn match_pattern(pattern: &str, name: &str) -> bool {
    let vendored = |s: &str| s.starts_with("vendor/") || s.contains("/vendor/");
    if vendored(name) && !vendored(pattern) {
        return false;
    }
    fn glob(parts: &[&str], s: &str) -> bool {
        match parts {
            [] => s.is_empty(),
            [last] => s.ends_with(last),
            [p, rest @ ..] => s.match_indices(p).any(|(i, _)| glob(rest, &s[i + p.len()..])),
        }
    }
    let parts: Vec<&str> = pattern.split("...").collect();
    let whole = match &parts[..] {
        [one] => *one == name,
        [first, rest @ ..] => name.strip_prefix(first).is_some_and(|s| glob(rest, s)),
        [] => false,
    };
    whole || pattern.strip_suffix("/...").is_some_and(|p| match_pattern(p, name))
}

#[cfg(test)]
mod tests {
    use super::match_pattern;

    #[test]
    fn patterns() {
        for (p, yes, no) in [
            ("net", &["net"][..], &["net/http", "ne"][..]),
            ("net/...", &["net", "net/http", "net/http/x"], &["network", "ne"]),
            ("net...", &["net", "net/http", "network"], &["ne"]),
            (".../x", &["a/x", "a/b/x"], &["x", "a/xy"]),
            ("a/...b/...", &["a/b", "a/cb/d"], &["a", "a/c"]),
            ("...", &["a", "a/b"], &["vendor/a", "a/vendor/b"]),
            ("vendor/...", &["vendor/a"], &["a"]),
        ] {
            assert!(yes.iter().all(|n| match_pattern(p, n)) && !no.iter().any(|n| match_pattern(p, n)), "{p}");
        }
    }
}
