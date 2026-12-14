//! Port of error_test.go: the errors in the files of syntax/testdata are declared
//! in comments. `// ERROR rx` refers to the line of the comment, `/* ERROR rx */` to
//! the token after it.

#[path = "../../testdir/src/regex.rs"]
#[allow(dead_code)]
mod regex;

use dyigo_syntax::scanner::{Comments, Event, Scanner, Tok};
use dyigo_syntax::{parse, SourceMap};
use std::collections::BTreeMap;
use std::path::Path;

type Declared = BTreeMap<(usize, usize), String>;

fn declared(src: &[u8], map: &SourceMap, base: u32) -> Declared {
    let mut out = Declared::new();
    let mut s = Scanner::new(src, base, Comments::All);
    let mut pattern = String::new();
    loop {
        s.next();
        for e in std::mem::take(&mut s.events) {
            let Event::Comment { start, len, .. } = e else { continue };
            let text = std::str::from_utf8(&src[start..start + len]).unwrap();
            if let Some(rx) = text.strip_prefix("// ERROR ") {
                let line = map.absolute_position(base + start as u32).line;
                out.insert((line, 0), rx.trim().into());
            } else if let Some(rx) = text.strip_prefix("/* ERROR ") {
                pattern = rx.trim_end_matches("*/").trim().into();
            }
        }
        if !pattern.is_empty() {
            let p = map.absolute_position(s.pos());
            out.insert((p.line, p.col), std::mem::take(&mut pattern));
        }
        if s.tok == Tok::Eof {
            return out;
        }
    }
}

/// Files that expect errors of branches.go, which is not ported: the checker
/// finds misplaced branch statements. Their other errors are still compared.
const BRANCHES: [&str; 2] = ["fallthrough.go", "issue70974.go"];

fn check(path: &Path) -> Vec<String> {
    let src = std::fs::read(path).unwrap();
    let mut map = SourceMap::default();
    let name = path.file_name().unwrap().to_str().unwrap();
    let base = map.add(name, &src);
    let mut want = declared(&src, &map, base);
    let mut bad = vec![];
    for e in parse(&src, base, &mut 0).1 {
        let p = map.absolute_position(e.pos);
        let key = if want.contains_key(&(p.line, p.col)) { (p.line, p.col) } else { (p.line, 0) };
        match want.get(&key) {
            None => bad.push(format!("{p}: unexpected error: {}", e.msg)),
            Some(rx) if regex::Regex::new(rx).unwrap().is_match(&e.msg) => drop(want.remove(&key)),
            Some(rx) => bad.push(format!("{p}: {:?} does not match {rx:?}", e.msg)),
        }
    }
    if BRANCHES.contains(&name) {
        want.retain(|_, rx| !rx.contains("fallthrough") && !rx.contains("label"));
    }
    bad.extend(want.iter().map(|((l, c), rx)| format!("{name}:{l}:{c}: missing error: {rx}")));
    bad
}

#[test]
fn syntax_errors() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/go/src/cmd/compile/internal/syntax/testdata");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let failed: Vec<_> = files.iter().map(|f| check(f)).filter(|b| !b.is_empty()).collect();
    println!("{} of {} files pass, {} without branch checks", files.len() - failed.len(), files.len(), BRANCHES.len());
    assert!(failed.is_empty(), "{}", failed.concat().join("\n"));
}
