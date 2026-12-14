//! The files that `//go:embed` patterns select. Oracle: resolveEmbed in
//! cmd/go/internal/load/pkg.go, embedFileList in cmd/compile/internal/staticdata/embed.go.

use dyigo_syntax::ast::File;
use dyigo_syntax::{Error, Pos};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The contents of the files chosen by the directives in `files`, whose package is in `dir`,
/// by the position of the variable declaration.
pub fn embeds(dir: &Path, files: &[&File], errs: &mut Vec<Error>) -> Vec<(Pos, Vec<(String, Vec<u8>)>)> {
    let mut chosen: BTreeMap<Pos, BTreeSet<String>> = BTreeMap::new();
    for d in files.iter().flat_map(|f| &f.pragmas) {
        let Some(args) = d.text.strip_prefix("go:embed").filter(|a| a.starts_with([' ', '\t'])) else { continue };
        // Other errors in the directive are reported by gccheck.
        let (Some(owner), Ok(patterns)) = (d.owner, dyigo_gccheck::embed_patterns(args)) else { continue };
        for p in patterns {
            match resolve(dir, &p) {
                Ok(list) => chosen.entry(owner).or_default().extend(list),
                Err(e) => errs.push(Error { pos: d.pos, msg: format!("pattern {p}: {e}") }),
            }
        }
    }
    let mut read = |pos: Pos, name: String| match std::fs::read(dir.join(&name)) {
        Ok(data) => Some((name, data)),
        Err(e) => {
            errs.push(Error { pos, msg: format!("embed {name}: {e}") });
            None
        }
    };
    chosen.into_iter().map(|(pos, names)| (pos, names.into_iter().filter_map(|n| read(pos, n)).collect())).collect()
}

fn resolve(dir: &Path, pattern: &str) -> Result<BTreeSet<String>, String> {
    let (glob, all) = pattern.strip_prefix("all:").map_or((pattern, false), |g| (g, true));
    let elems: Vec<&str> = glob.split('/').collect();
    let valid = elems.iter().all(|e| !e.is_empty() && *e != "." && *e != "..");
    if !valid || elems.iter().any(|e| matches(e, "").is_none()) {
        return Err("invalid pattern syntax".into());
    }
    let mut found = vec![String::new()];
    for e in elems {
        let mut next = vec![];
        for d in found {
            next.extend(entries(&dir.join(&d)).into_iter().filter(|n| matches(e, n) == Some(true)).map(|n| join(&d, &n)));
        }
        found = next;
    }
    let mut list = BTreeSet::new();
    for rel in found {
        let meta = std::fs::symlink_metadata(dir.join(&rel)).map_err(|e| e.to_string())?;
        let what = if meta.is_dir() { "directory" } else { "file" };
        let fail = |why: String| Err(format!("cannot embed {what} {rel}: {why}"));
        // No part of the path may begin another module.
        let mut path = rel.as_str();
        loop {
            if dir.join(path).join("go.mod").exists() {
                return fail("in different module".into());
            }
            let (parent, elem) = path.rsplit_once('/').unwrap_or(("", path));
            if path != rel && std::fs::symlink_metadata(dir.join(path)).is_ok_and(|m| !m.is_dir()) {
                return fail(format!("in non-directory {path}"));
            }
            if is_bad_name(elem) {
                return fail(format!("{} {elem}", if path == rel { "invalid name" } else { "in invalid directory" }));
            }
            if parent.is_empty() {
                break;
            }
            path = parent;
        }
        if meta.is_file() {
            list.insert(rel);
        } else if meta.is_dir() {
            let mut inside = BTreeSet::new();
            walk(dir, &rel, all, &mut inside)?;
            if inside.is_empty() {
                return fail("contains no embeddable files".into());
            }
            list.append(&mut inside);
        } else {
            return Err(format!("cannot embed irregular file {rel}"));
        }
    }
    if list.is_empty() { Err("no matching files found".into()) } else { Ok(list) }
}

/// Gathers the files of a directory that would be packaged into a module.
fn walk(root: &Path, rel: &str, all: bool, list: &mut BTreeSet<String>) -> Result<(), String> {
    for name in entries(&root.join(rel)) {
        let path = join(rel, &name);
        let Ok(meta) = std::fs::symlink_metadata(root.join(&path)) else { continue };
        let hidden = name.starts_with(['.', '_']);
        if is_bad_name(&name) || hidden && !all {
            if meta.is_dir() || hidden {
                continue;
            }
            return Err(format!("cannot embed file {path}: invalid name {name}"));
        }
        if meta.is_dir() {
            if !root.join(&path).join("go.mod").exists() {
                walk(root, &path, all, list)?;
            }
        } else if meta.is_file() {
            list.insert(path);
        }
    }
    Ok(())
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.into() } else { format!("{dir}/{name}") }
}

/// The names in a directory; none if it is not one.
fn entries(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
    names.collect::<BTreeSet<_>>().into_iter().collect()
}

/// isBadEmbedName, with checkElem of golang.org/x/mod/module.
fn is_bad_name(name: &str) -> bool {
    let ok = |c: char| if c.is_ascii() { c.is_ascii_alphanumeric() || "!#$%&()+,-.=@[]^_{}~ ".contains(c) } else { c.is_alphabetic() };
    let short = name.split('.').next().unwrap().to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&&short[..])
        || ["COM", "LPT"].iter().any(|p| matches!(short.strip_prefix(p).map(str::as_bytes), Some([b'1'..=b'9'])));
    name.is_empty() || name.ends_with('.') || !name.chars().all(ok) || device || [".bzr", ".hg", ".git", ".svn"].contains(&name)
}

/// path.Match for a single path element; `None` if the pattern is malformed.
fn matches(pattern: &str, name: &str) -> Option<bool> {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let items = parse(&p)?;
    fn run(items: &[Item], n: &[char]) -> bool {
        match (items, n) {
            ([], n) => n.is_empty(),
            ([Item::Star, rest @ ..], n) => (0..=n.len()).any(|i| run(rest, &n[i..])),
            ([i, rest @ ..], [c, n @ ..]) => i.accepts(*c) && run(rest, n),
            _ => false,
        }
    }
    Some(run(&items, &n))
}

enum Item {
    Star,
    Any,
    Char(char),
    Class { negated: bool, ranges: Vec<(char, char)> },
}

impl Item {
    fn accepts(&self, c: char) -> bool {
        match self {
            Item::Star => false,
            Item::Any => true,
            Item::Char(x) => *x == c,
            Item::Class { negated, ranges } => ranges.iter().any(|(a, b)| (*a..=*b).contains(&c)) != *negated,
        }
    }
}

/// getEsc: one end of a range in a class.
fn bound(p: &mut &[char]) -> Option<char> {
    let escaped = p.first() == Some(&'\\');
    let c = *p.get(escaped as usize)?;
    *p = &p[1 + escaped as usize..];
    (escaped || c != '-' && c != ']').then_some(c)
}

fn parse(mut p: &[char]) -> Option<Vec<Item>> {
    let mut out = vec![];
    while let Some((c, rest)) = p.split_first() {
        p = rest;
        out.push(match c {
            '*' => Item::Star,
            '?' => Item::Any,
            '\\' => {
                let (c, rest) = p.split_first()?;
                p = rest;
                Item::Char(*c)
            }
            '[' => {
                let negated = p.first() == Some(&'^');
                p = &p[negated as usize..];
                let mut ranges = vec![];
                while ranges.is_empty() || *p.first()? != ']' {
                    let lo = bound(&mut p)?;
                    let hi = if p.first() == Some(&'-') {
                        p = &p[1..];
                        bound(&mut p)?
                    } else {
                        lo
                    };
                    ranges.push((lo, hi));
                }
                p = &p[1..];
                Item::Class { negated, ranges }
            }
            c => Item::Char(*c),
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        for (p, n, want) in [
            ("a*c", "abbc", Some(true)), ("a*c", "abd", Some(false)), ("?", "é", Some(true)), ("[a-c]x", "bx", Some(true)),
            ("[^a-c]x", "bx", Some(false)), ("\\*", "*", Some(true)), ("[", "a", None), ("[]a]", "a", None), ("[a-]", "a", None),
            ("a\\", "a", None), ("[\\]]", "]", Some(true)), ("*", "", Some(true)),
        ] {
            assert_eq!(matches(p, n), want, "{p} {n}");
        }
    }

    #[test]
    fn bad_names() {
        assert!(["", "a.", "a:b", "con.txt", "LPT1", ".git", "a*"].iter().all(|n| is_bad_name(n)));
        assert!(["a b", "com0", "é", ".x", "-a", "console"].iter().all(|n| !is_bad_name(n)));
    }
}
