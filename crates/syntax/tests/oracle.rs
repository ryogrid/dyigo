//! Every file of the official tree that is expected to be valid must parse.
use dyigo_syntax::{parser::parse_file, SourceMap};
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().unwrap() != "testdata" {
                walk(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "go") {
            out.push(p);
        }
    }
}

#[test]
fn parses_official_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/go");
    let mut files = vec![];
    walk(&root.join("src"), &mut files);
    let mut tests = vec![];
    walk(&root.join("test"), &mut tests);
    files.extend(tests.into_iter().filter(|p| {
        let s = String::from_utf8_lossy(&std::fs::read(p).unwrap()).into_owned();
        matches!(s.split_whitespace().nth(1), Some("run" | "compile" | "build"))
    }));
    assert!(files.len() > 5000, "reference/go is missing; run git submodule update --init");
    let (mut bad, mut map, mut id) = (vec![], SourceMap::default(), 0);
    for f in &files {
        let src = std::fs::read(f).unwrap();
        let base = map.add(f.to_str().unwrap(), &src);
        if let Err(e) = parse_file(&src, base, &mut id) {
            bad.push(format!("{}: {}", map.position(e.pos), e.msg));
        }
    }
    assert!(bad.is_empty(), "{} of {} files failed:\n{}", bad.len(), files.len(), bad[..bad.len().min(25)].join("\n"));
    println!("parsed {} files, {id} expressions", files.len());
}
