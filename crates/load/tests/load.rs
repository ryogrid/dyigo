use dyigo_load::{Loader, Program, Source};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}
fn loader() -> Loader {
    Loader::new(root().join("reference/go"))
}
fn messages(l: &Loader, p: &Program) -> Vec<String> {
    let m = l.source_map.borrow();
    p.syntax_errors.iter().chain(&p.import_errors).map(|e| format!("{}: {}", m.position(e.pos), e.msg)).collect()
}
fn paths(p: &Program) -> Vec<&str> {
    p.packages.iter().map(|p| p.path.as_str()).collect()
}

/// A directory of test files, removed at the end.
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str, files: &[(&str, &str)]) -> Dir {
        let d = std::env::temp_dir().join(format!("dyigo-load-{}-{name}", std::process::id()));
        for (f, text) in files {
            let path = d.join(f);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Files by package as `go list` sees them; `None` if the oracle is not built.
fn go_list(pkg: &str) -> Option<BTreeSet<String>> {
    let goroot = root().join("target/oracle");
    if !goroot.join("bin/go").exists() {
        return None;
    }
    let out = Command::new(goroot.join("bin/go"))
        .args(["list", "-deps", "-f", "{{.ImportPath}} {{.GoFiles}} {{.SFiles}}", pkg])
        .envs([("GOTOOLCHAIN", "local"), ("GOFLAGS", "-mod=mod"), ("CGO_ENABLED", "0"), ("GOENV", "off")])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // make.bash generates zversion.go, which has no declarations.
    let out = String::from_utf8(out.stdout).unwrap().replace(" zversion.go", "");
    Some(out.lines().filter(|l| !l.starts_with("unsafe ")).map(Into::into).collect())
}

#[test]
fn standard_library() {
    for pkg in ["fmt", "net/http"] {
        let mut l = loader();
        let p = l.load_paths(&[pkg]);
        assert_eq!(messages(&l, &p), [""; 0]);
        assert_eq!(p.packages.last().unwrap().path, pkg);
        let mut seen = BTreeSet::new();
        for q in &p.packages {
            assert!(q.imports.values().all(|i| seen.contains(i.as_str())), "{} comes before its imports", q.path);
            seen.insert(q.path.as_str());
        }
        assert!(seen.contains("runtime") && p.package(pkg).unwrap().go_version == "go1.27");
        let names = |v: &[PathBuf]| v.iter().map(|f| f.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>().join(" ");
        let got: BTreeSet<_> = p.packages.iter().map(|q| format!("{} [{}] [{}]", q.path, names(&q.file_names), names(&q.asm_files))).collect();
        match go_list(pkg) {
            Some(want) => {
                let diff: Vec<_> = got.symmetric_difference(&want).collect();
                assert!(diff.is_empty(), "{pkg}: {diff:#?}");
                println!("{pkg}: {} packages as go list", got.len());
            }
            None => println!("{pkg}: {} packages; target/oracle is missing, not compared", got.len()),
        }
    }
}

#[test]
fn module() {
    let d = Dir::new("module", &[
        ("go.mod", "module example.com/m\n\ngo 1.21\n"),
        ("main.go", "package main\n\nimport (\n\t\"example.com/m/b\"\n\t\"golang.org/x/net/idna\"\n\t\"nope\"\n\tm \"math/bits\"\n)\n"),
        ("main_test.go", "package main\nsyntax error\n"),
        ("main_windows.go", "package other\n"),
        ("b/b.go", "package b\n\nimport _ \"example.com/m/c\"\n"),
        ("c/c.go", "package c\n\nimport _ \"example.com/m/b\"\nvar = 1\n"),
    ]);
    let mut l = loader();
    l.set_module(&d.0).unwrap();
    let p = l.load_dir(&d.0);
    let goroot = root().join("reference/go");
    let mut got = messages(&l, &p);
    got.iter_mut().for_each(|m| *m = m.replace(&format!("{}/", d.0.display()), "").replace(goroot.to_str().unwrap(), "$GOROOT"));
    assert_eq!(got, [
        "c/c.go:4:5: syntax error: unexpected =, expected name",
        "c/c.go:4:7: syntax error: unexpected literal 1, expected type",
        "c/c.go:3:10: import cycle not allowed: example.com/m/b imports example.com/m/c imports example.com/m/b",
        "main.go:5:2: no required module provides package golang.org/x/net/idna",
        "main.go:6:2: package nope is not in std ($GOROOT/src/nope)",
    ]);
    let mut got = paths(&p);
    got.retain(|p| !p.starts_with("internal/"));
    assert_eq!(got, ["example.com/m/c", "example.com/m/b", "math/bits", "example.com/m"]);
    assert_eq!(p.packages.last().unwrap().go_version, "go1.21");
}

#[test]
fn overlay_and_extra_packages() {
    let d = Dir::new("overlay", &[
        ("std/MANIFEST", ""),
        ("std/errors/errors.go", "package errors\n\nimport _ \"dyigo/new\"\n"),
        ("std/errors/join.go", "//go:build ignore\n\npackage errors\n"),
        ("std/errors/wrap.go", "package errors\n"),
        ("std/dyigo/new/new.go", "package new\n"),
        ("a.go", "package a\n"),
        ("b.go", "package main\n\nimport (\n\t\"./a\"\n\t\"errors\"\n)\n"),
    ]);
    let mut l = loader();
    l.set_overlay(&d.0.join("std")).unwrap();
    l.local_prefix = Some("test".into());
    l.extra.insert("test/a".into(), Source::Files(vec![d.0.join("a.go")]));
    let p = l.load_files(&[d.0.join("b.go")]);
    assert_eq!(messages(&l, &p), [""; 0]);
    assert_eq!(paths(&p), ["test/a", "dyigo/new", "errors", "command-line-arguments"]);
    assert_eq!(p.package("errors").unwrap().file_names, [d.0.join("std/errors/errors.go"), d.0.join("std/errors/wrap.go")]);
    assert_eq!(p.packages[3].imports["./a"], "test/a");
}

#[test]
fn test_programs() {
    let d = Dir::new("test", &[
        ("go.mod", "module m\n\ngo 1.27\n"),
        ("a/a.go", "package a\n"),
        ("a/a_test.go", "package a\n\nimport \"testing\"\n\nfunc TestA(t *testing.T) {}\nfunc Testa() {}\n"),
        ("a/a_windows_test.go", "package a\n\nfunc TestW() {}\n"),
        ("a/x_test.go", "package a_test\n\nimport _ \"m/b\"\n\nfunc ExampleB() {\n\t// Output: \\\n}\nfunc ExampleC() {}\n"),
        ("b/b.go", "package b\n\nimport _ \"m/a\"\n"),
        ("c/c_test.go", "package c\n\nimport _ \"m/d\"\n"),
        ("c/c.go", "package c\n"),
        ("d/d.go", "package d\n\nimport _ \"m/c\"\n"),
        ("e/e_test.go", "package e\n\nfunc TestE(t int) {}\n"),
    ]);
    let mut l = loader();
    l.set_module(&d.0).unwrap();
    let args = ["./...", "./a", "std"].map(String::from);
    let found: Vec<String> = l.packages(&args, &d.0).unwrap().into_iter().map(|p| p.0).collect();
    assert_eq!(found[..5], ["m/a", "m/b", "m/c", "m/d", "m/e"]);
    assert!(found.contains(&"errors".into()) && !found.iter().any(|p| p.starts_with("cmd") || p == "builtin"));

    let p = l.load_test("m/a").unwrap().unwrap();
    assert_eq!(messages(&l, &p), [""; 0]);
    assert_eq!(paths(&p).into_iter().filter(|p| p.starts_with("m/")).collect::<Vec<_>>(), ["m/a", "m/b", "m/a_test", "m/a.test"]);
    let a = p.package("m/a").unwrap();
    assert_eq!(a.file_names.iter().map(|f| f.file_name().unwrap()).collect::<Vec<_>>(), ["a.go", "a_test.go"]);
    assert!(l.load_test("m/b").unwrap().is_none());
    let p = l.load_test("m/c").unwrap().unwrap();
    assert!(messages(&l, &p)[0].ends_with("import cycle not allowed in test: m/c imports m/d imports m/c"));
    let e = l.load_test("m/e").err().unwrap();
    assert!(e.ends_with("e_test.go:3:6: wrong signature for TestE, must be: func TestE(t *testing.T)"), "{e}");
}
