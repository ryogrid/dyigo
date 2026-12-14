//! Runs the programs in tests/diff, which are files or directories, and compares with the
//! recorded behaviour of the official go1.27.4 (tools/record-diff.sh). Tracebacks are not compared before M3.
use std::path::{Path, PathBuf};
use std::process::Command;

fn until_traceback(s: &str) -> String {
    s.split("\ngoroutine ").next().unwrap().trim_end().to_string()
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
            if stress == "1" && stem == "conc" {
                continue; // allocates too much for a collection each time
            }
            let exe = std::env::temp_dir().join(format!("dyigo-diff-{stem}-{}", std::process::id()));
            let b = Command::new(&dyigo).arg("build").args(opt).arg("-o").arg(&exe).arg(&src).output().unwrap();
            assert!(b.status.success(), "{}: {}", src.display(), String::from_utf8_lossy(&b.stderr));
            let r = Command::new(&exe).env("DYIGO_GCSTRESS", stress).output().unwrap();
            std::fs::remove_file(&exe).unwrap();
            assert_eq!(format!("exit {}", r.status.code().unwrap()), code, "{} {opt:?}", src.display());
            let got = String::from_utf8_lossy(&[r.stdout, r.stderr].concat()).into_owned();
            assert_eq!(until_traceback(&got), until_traceback(want), "{} {opt:?} stress={stress}", src.display());
            n += 1;
        }
    }
    assert!(n >= 8);
}
