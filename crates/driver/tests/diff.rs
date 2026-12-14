//! Runs the programs in tests/diff, which are files or directories, and compares with the
//! recorded behaviour of the official go1.27.4 (tools/record-diff.sh).
use std::path::{Path, PathBuf};
use std::process::Command;

/// Removes from tracebacks what may differ: numbers of goroutines, arguments and
/// addresses, and for code of the runtime also files and lines.
fn normalize(s: &str) -> String {
    let lines: Vec<_> = s.trim_end().lines().collect();
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        let before = |t: &str| l.find(t).map_or(*l, |i| &l[..i]);
        let next = lines.get(i + 1).copied().unwrap_or("");
        out.push(if l.starts_with("goroutine ") && l.ends_with("]:") {
            format!("goroutine {}", &l[l.find('[').unwrap()..])
        } else if l.starts_with("[signal ") {
            before(" addr=").to_string()
        } else if l.starts_with('\t') && l.contains(":") {
            let place = before(" +0x").trim_start();
            let (file, line) = place.rsplit_once(':').unwrap();
            let (dir, base) = file.rsplit_once('/').unwrap_or(("", file));
            if dir.ends_with("/runtime") { "\truntime".into() } else { format!("\t{base}:{line}") }
        } else if next.starts_with('\t') && l.starts_with("created by ") {
            before(" in goroutine ").into()
        } else if next.starts_with('\t') && l.ends_with(')') {
            format!("{}()", &l[..l.rfind('(').unwrap()])
        } else {
            l.to_string()
        });
    }
    out.join("\n")
}

#[test]
fn matches_official_toolchain() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dyigo = PathBuf::from(env!("CARGO_BIN_EXE_dyigo"));
    if !dyigo.with_file_name("libdyigo_rt.a").exists() {
        panic!("run `cargo build` for the whole workspace first");
    }
    let mut n = 0;
    for e in std::fs::read_dir(root.join("tests/diff")).unwrap().flatten() {
        let src = e.path();
        if src.extension().is_none_or(|x| x != "go") && !src.is_dir() {
            continue;
        }
        let want = std::fs::read_to_string(src.with_extension("want")).unwrap();
        let (code, want) = want.split_once('\n').unwrap();
        for (opt, stress) in [(None, "0"), (Some("-O0"), "0"), (None, "1")] {
            let stem = src.file_stem().unwrap().to_str().unwrap();
            if stem == "fma" && opt.is_some() {
                continue; // nothing is fused then
            }
            // One allocates too much for a collection each time, the other counts collections.
            if stress == "1" && ["conc", "gcoff"].contains(&stem) {
                continue;
            }
            let exe = std::env::temp_dir().join(format!("dyigo-diff-{stem}-{}", std::process::id()));
            let b = Command::new(&dyigo).arg("build").args(opt).arg("-o").arg(&exe).arg(&src).output().unwrap();
            assert!(b.status.success(), "{}: {}", src.display(), String::from_utf8_lossy(&b.stderr));
            let r = Command::new(&exe).env("DYIGO_GCSTRESS", stress).output().unwrap();
            std::fs::remove_file(&exe).unwrap();
            assert_eq!(format!("exit {}", r.status.code().unwrap()), code, "{} {opt:?}", src.display());
            let got = String::from_utf8_lossy(&[r.stdout, r.stderr].concat()).into_owned();
            let (got, want) = (normalize(&got), normalize(want));
            if let Some((g, w)) = got.lines().zip(want.lines()).find(|(g, w)| g != w) {
                panic!("{} {opt:?} stress={stress}: got {g:?}, want {w:?} in\n{got}", src.display());
            }
            assert_eq!(got.lines().count(), want.lines().count(), "{} {opt:?} stress={stress}", src.display());
            n += 1;
        }
    }
    assert!(n >= 8);
}
