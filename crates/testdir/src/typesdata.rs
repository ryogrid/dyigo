//! The suites of the type checker, src/internal/types/testdata and
//! cmd/compile/internal/types2/testdata. Oracle: types2/check_test.go.
//!
//! Expected errors are comments `/* ERROR "substring" */` or `/* ERRORx "regexp" */`
//! after the token at which the error is reported. Each test runs in a process of
//! its own: a checker that panics, overflows the stack or does not terminate must
//! not end the others, and the workspace is built with panic = "abort".

use crate::recipe::Verdict;
use crate::regex::Regex;
use crate::run::output;
use dyigo_load::{Loader, RELEASE};
use dyigo_syntax::scanner::{unquote, Comments, Event, LitKind, Scanner, Tok};
use dyigo_syntax::{constraint, SourceMap};
use dyigo_types2::{Checker, Config};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const TIMEOUT_SECS: u64 = 60;
const STACK: usize = 256 << 20;

/// Directory under reference/go/src and tolerance for the column of errors.
const SUITES: [(&str, usize); 5] = [
    ("internal/types/testdata/check", 50),
    ("internal/types/testdata/spec", 20),
    ("internal/types/testdata/examples", 125),
    ("internal/types/testdata/fixedbugs", 100),
    ("cmd/compile/internal/types2/testdata/local", 0),
];

/// The tests, as paths under reference/go/src. A directory is one package.
pub fn list(src: &Path) -> Vec<String> {
    let mut out = vec![];
    for (dir, _) in SUITES {
        let entries = std::fs::read_dir(src.join(dir)).into_iter().flatten().flatten();
        out.extend(entries.map(|e| format!("{dir}/{}", e.file_name().to_string_lossy())));
    }
    out.sort();
    out
}

/// Runs a test in another process, this program with the option --typesdata-child.
pub fn run(root: &Path, name: &str, tmp: &Path) -> (Verdict, String) {
    if let Err(e) = std::fs::create_dir(tmp) {
        return (Verdict::Fail, e.to_string());
    }
    let mut c = Command::new(std::env::current_exe().unwrap());
    let (status, out) = output(c.arg("--typesdata-child").arg(root).arg(name), tmp, TIMEOUT_SECS);
    let _ = std::fs::remove_dir_all(tmp);
    let out = String::from_utf8_lossy(&out);
    let out = out.trim_end();
    match status {
        None => (Verdict::Fail, "timeout".into()),
        Some(s) if s.success() => (Verdict::Pass, String::new()),
        Some(s) if s.code() == Some(SKIPPED) => (Verdict::Skip, out.into()),
        Some(s) if s.code() == Some(1) => (Verdict::Fail, out.into()),
        // A panic: the message is on the line after the location.
        Some(s) => {
            let mut l = out.lines().skip_while(|l| !l.contains("panicked"));
            let why = l.next().map(|a| format!("{a} {}", l.next().unwrap_or("")));
            (Verdict::Fail, why.or(out.lines().find(|l| l.contains("overflowed")).map(Into::into)).unwrap_or(format!("{s}")))
        }
    }
}

const SKIPPED: i32 = 3;
const PANICKED: i32 = 101;

/// The other process: exits with 0 if the test passes, or 1 after printing why not.
pub fn child(root: &Path, name: &str) -> ! {
    // Exit rather than abort, which would write a core dump.
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        std::process::exit(PANICKED)
    }));
    let (root, name) = (root.to_path_buf(), name.to_string());
    let test = std::thread::Builder::new().stack_size(STACK).spawn(move || {
        let delta = SUITES.iter().find(|s| name.starts_with(s.0)).map_or(0, |s| s.1);
        let r = check_package(&root, &root.join("src").join(&name), delta);
        let code = match &r {
            Ok(None) => 0,
            Ok(Some(why)) => {
                println!("{why}");
                SKIPPED
            }
            Err(e) => {
                println!("{e}");
                1
            }
        };
        std::process::exit(code)
    });
    let _ = test.unwrap().join();
    std::process::exit(PANICKED)
}

/// Flags from a first line like `// -lang=go1.20`.
#[derive(Default, Debug, PartialEq)]
struct Flags {
    lang: String,
    goexperiment: String,
    fake_import_c: bool,
}

fn parse_flags(src: &str) -> Result<Flags, String> {
    let mut f = Flags::default();
    let line = src.split('\n').next().unwrap_or("");
    let Some(text) = line.strip_prefix("//").map(str::trim).filter(|l| l.starts_with('-')) else { return Ok(f) };
    let mut words = text.split_whitespace();
    while let Some(w) = words.next() {
        let (name, value) = w.trim_start_matches('-').split_once('=').map_or((w.trim_start_matches('-'), None), |(n, v)| (n, Some(v)));
        match name {
            "lang" => f.lang = value.or_else(|| words.next()).unwrap_or("").into(),
            "goexperiment" => f.goexperiment = value.or_else(|| words.next()).unwrap_or("").into(),
            "fakeImportC" => f.fake_import_c = value != Some("false"),
            _ => return Err(format!("unknown flag -{name}")),
        }
    }
    Ok(f)
}

/// Does the first build constraint permit the file? Only the system, the architecture and
/// release tags count.
fn should_test(src: &str) -> bool {
    let release = |t: &str| t.strip_prefix("go1.").and_then(|v| v.parse().ok()).is_some_and(|v: u32| (1..=RELEASE).contains(&v));
    let c = src.lines().take_while(|l| !l.starts_with("package ")).find_map(constraint::parse);
    c.is_none_or(|c| c.eval(&|t| t == "linux" || t == "amd64" || release(t)))
}

/// `Ok(Some(reason))` if the test is skipped.
fn check_package(goroot: &Path, path: &Path, delta: usize) -> Result<Option<String>, String> {
    let mut files: Vec<PathBuf> = vec![path.into()];
    if path.is_dir() {
        files = std::fs::read_dir(path).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        files.sort();
    }
    let mut sources = vec![];
    for f in files {
        let src = std::fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        if should_test(&String::from_utf8_lossy(&src)) {
            sources.push((f, src));
        }
    }
    if sources.is_empty() {
        return Ok(Some("all files skipped by build tags".into()));
    }
    let flags = parse_flags(&String::from_utf8_lossy(&sources[0].1))?;

    let mut loader = Loader::new(goroot.into());
    loader.tags.set_experiments(&flags.goexperiment);
    // Imports that fail are reported by the checker itself.
    let program = loader.load_files(&sources.iter().map(|s| s.0.clone()).collect::<Vec<_>>());
    let map = loader.source_map.clone();
    let (main, deps) = program.packages.split_last().ok_or_else(|| program.import_errors.first().map_or(String::new(), |e| e.msg.clone()))?;
    if let Some(i) = main.files.iter().position(|f| f.package.name.is_empty()) {
        let e = program.syntax_errors.first().map_or("", |e| &e.msg);
        return Err(format!("{}: {e}", main.file_names[i].display()));
    }

    let mut c = Checker::new(Config { test_funcs: true, ..Config::default() }, map.clone());
    // What the dependencies are needed for is only their declarations.
    (c.conf.ignore_func_bodies, c.conf.disable_unused_import_check) = (true, true);
    for p in deps {
        c.conf.go_version = p.go_version.clone();
        let checked = c.check_package(&p.path, p.files.clone());
        if let Some(e) = c.errors.first() {
            return Err(format!("in package {}: {}: {}", p.path, map.borrow().position(e.pos), e.msg));
        }
        c.pkg_map.insert(p.path.clone(), checked.pkg);
        // Vendored packages are imported without the prefix.
        if let Some(short) = p.path.strip_prefix("vendor/") {
            c.pkg_map.insert(short.into(), checked.pkg);
        }
    }
    (c.conf.ignore_func_bodies, c.conf.disable_unused_import_check) = (false, false);
    (c.conf.go_version, c.conf.fake_import_c) = (flags.lang, flags.fake_import_c);
    c.check_package(&main.name, main.files.clone());

    let late = main.files.iter().flat_map(|f| &f.check_errors);
    let mut errors: Vec<_> = program.syntax_errors.iter().chain(late).map(|e| (e.pos, e.msg.clone())).collect();
    errors.extend(c.errors.iter().map(|e| (e.pos, e.msg.clone())));
    let errors = located(&map.borrow(), errors);
    match_errors(&sources, &errors, delta).map(|()| None)
}

#[derive(Debug, Clone)]
pub struct Located {
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub msg: String,
}

fn located(map: &SourceMap, errors: Vec<(dyigo_syntax::Pos, String)>) -> Vec<Located> {
    errors
        .into_iter()
        .map(|(pos, msg)| {
            let p = map.absolute_position(pos);
            Located { file: p.file, line: p.line, col: p.col, msg }
        })
        .collect()
}

/// The comments whose text begins with " ERROR " or " ERRORx ", by the line of the
/// token before them, with its column and the text (`syntax.CommentMap`).
fn comment_map(src: &[u8]) -> BTreeMap<usize, Vec<(usize, String)>> {
    let mut out: BTreeMap<usize, Vec<(usize, String)>> = BTreeMap::new();
    let mut map = SourceMap::default();
    let base = map.add("", src);
    let mut s = Scanner::new(src, base, Comments::All);
    let mut prev = (0, 0);
    loop {
        s.next();
        for e in s.events.drain(..) {
            let Event::Comment { start, len, .. } = e else { continue };
            let text = String::from_utf8_lossy(&src[start + 2..start + len]);
            let text = if src[start + 1] == b'*' { &text[..text.len() - 2] } else { &text };
            if text.starts_with(" ERROR ") || text.starts_with(" ERRORx ") {
                out.entry(prev.0).or_default().push((prev.1, text.to_string()));
            }
        }
        // Semicolons that are not in the source are no tokens.
        if s.tok != Tok::Semi || s.semi() == "semicolon" {
            let p = map.absolute_position(s.pos());
            prev = (p.line, p.col);
        }
        if s.tok == Tok::Eof {
            return out;
        }
    }
}

/// Value of a Go string literal, or of a rune literal.
fn unquote_pattern(s: &str) -> Option<String> {
    let mut sc = Scanner::new(s.as_bytes(), 0, Comments::Directives);
    sc.next();
    let ok = sc.tok == Tok::Literal && sc.kind == LitKind::Str && !sc.bad && sc.lit().len() == s.len();
    ok.then(|| String::from_utf8_lossy(&unquote(s.as_bytes())).into_owned())
}

/// Compares the errors with the comments in the sources. Each error must match a
/// comment on its line, the one with the nearest column if there are several, and
/// each comment must match an error.
pub fn match_errors(sources: &[(PathBuf, Vec<u8>)], errors: &[Located], delta: usize) -> Result<(), String> {
    let mut bad = vec![];
    let mut want: BTreeMap<String, _> = sources.iter().map(|(f, src)| (f.display().to_string(), comment_map(src))).collect();
    for e in errors {
        let at = format!("{}:{}:{}", e.file, e.line, e.col);
        let mut none = vec![];
        let list = want.get_mut(&e.file).and_then(|m| m.get_mut(&e.line)).unwrap_or(&mut none);
        let mut best: Option<(usize, usize)> = None;
        for (i, (col, text)) in list.iter().enumerate() {
            let (pattern, regex) = match text.strip_prefix(" ERRORx ") {
                Some(p) => (p.trim(), true),
                None => (text.strip_prefix(" ERROR ").unwrap_or(text).trim(), false),
            };
            let Some(p) = unquote_pattern(pattern) else {
                bad.push(format!("{}:{}:{col}: invalid ERROR pattern (cannot unquote {pattern})", e.file, e.line));
                continue;
            };
            let found = if !regex {
                e.msg.contains(&p)
            } else {
                match Regex::new(&p) {
                    Ok(r) => r.is_match(&e.msg),
                    Err(m) => {
                        bad.push(format!("{}:{}:{col}: {m}", e.file, e.line));
                        continue;
                    }
                }
            };
            let d = e.col.abs_diff(*col);
            if found && best.is_none_or(|b| d < b.1) {
                best = Some((i, d));
            }
        }
        let Some((i, d)) = best else {
            bad.push(format!("{at}: no error expected: {:?}", e.msg));
            continue;
        };
        if d > delta {
            bad.push(format!("{at}: got col = {}; want {}", e.col, list[i].0));
        }
        list.remove(i);
    }
    for (file, lines) in &want {
        for (line, list) in lines {
            bad.extend(list.iter().map(|(col, text)| format!("{file}:{line}:{col}: unreported error:{text}")));
        }
    }
    if bad.is_empty() { Ok(()) } else { Err(bad.join("\n")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, errors: &[(usize, usize, &str)], delta: usize) -> Result<(), String> {
        let errors: Vec<_> = errors.iter().map(|(l, c, m)| Located { file: "x.go".into(), line: *l, col: *c, msg: m.to_string() }).collect();
        match_errors(&[("x.go".into(), src.into())], &errors, delta)
    }

    #[test]
    fn comments() {
        let src = "package p\n/* ERROR \"a\" */ var x /* ERROR \"b\" */ = 1 // ERRORx `c`\n\n// ERROR \"d\"\n/* other */ func f /*ERROR \"no\"*/ ()\n";
        let m = comment_map(src.as_bytes());
        // The comment at the start of line 2 belongs to the token before it.
        assert_eq!(m[&1], [(9, " ERROR \"a\" ".to_string())]);
        assert_eq!(m[&2], [(21, " ERROR \"b\" ".to_string()), (41, " ERRORx `c`".into()), (41, " ERROR \"d\"".into())]);
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn matching() {
        let src = "package p\nvar x /* ERROR \"foo\" */ = y /* ERRORx `fo+ [a-z]` */ + z\n";
        assert_eq!(run(src, &[(2, 5, "a foo"), (2, 27, "foo b")], 0), Ok(()));
        // The nearest comment is used, whatever the order.
        assert_eq!(run(src, &[(2, 27, "foo b"), (2, 5, "foo c")], 0), Ok(()));
        assert_eq!(run(src, &[(2, 27, "foo b"), (2, 7, "foo c")], 1).unwrap_err(), "x.go:2:7: got col = 7; want 5");
        assert_eq!(run(src, &[(2, 27, "foo b"), (2, 7, "foo c")], 2), Ok(()));
        assert_eq!(
            run(src, &[(2, 27, "foo b"), (3, 5, "foo")], 0).unwrap_err(),
            "x.go:3:5: no error expected: \"foo\"\nx.go:2:5: unreported error: ERROR \"foo\" "
        );
        // A substring is not a regular expression; escapes are interpreted.
        assert_eq!(run("package p // ERROR \"a.b\\\"\"\n", &[(1, 1, "a.b\"")], 20), Ok(()));
        assert!(run("package p // ERROR \"a.b\"\n", &[(1, 1, "axb")], 20).is_err());
        assert!(run("package p // ERROR a\n", &[(1, 1, "a")], 20).unwrap_err().contains("cannot unquote a"));
        // Two errors need two comments.
        assert!(run("package p // ERROR \"a\"\n", &[(1, 9, "a"), (1, 9, "a")], 0).is_err());
    }

    #[test]
    fn flags_and_tags() {
        assert_eq!(parse_flags("// -lang=go1.20\npackage p").unwrap(), Flags { lang: "go1.20".into(), ..Flags::default() });
        let f = parse_flags("// -lang go1.20 -fakeImportC -goexperiment=x\n").unwrap();
        assert_eq!(f, Flags { lang: "go1.20".into(), goexperiment: "x".into(), fake_import_c: true });
        assert_eq!(parse_flags("// Copyright - x\n").unwrap(), Flags::default());
        assert!(parse_flags("// -foo\n").is_err());
        assert!(should_test("package p\n//go:build ignore\n") && should_test("//go:build go1.21\n\npackage p\n"));
        assert!(!should_test("//go:build unix || go1.99\n\npackage p\n"));
    }
}
