//! Runs the official tests of reference/go/test and of the type checker
//! (design/07-testing.md). Oracle: src/cmd/internal/testdir/testdir_test.go.

mod errorcheck;
mod recipe;
mod run;
mod typesdata;

use recipe::{Recipe, Verdict};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const USAGE: &str = "usage: dyigo-testdir [flags] [test ...]

Runs all tests of reference/go/test, or those given: x.go is the test of that
name, anything else selects the tests that contain the text.

  --kind k,...     only recipes of these kinds (run, errorcheck, rundir, ...); default all
  --typesdata      run the suites of the type checker instead, without the dyigo command
  --ratchet file   fail if a test listed there does not pass
  --update file    add newly passing tests to the file
  --dyigo file     the compiler; default is the one next to this program
  -j n             number of tests run at the same time
  -v               print a line for every test, and failures in full";

/// Directories with tests, as in the oracle.
const DIRS: [&str; 14] = [
    ".", "ken", "chan", "interface", "internal/runtime/sys", "syntax", "dwarf", "fixedbugs", "codegen", "abi", "typeparam",
    "typeparam/mdempsky", "arenas", "simd",
];

struct Options {
    verbose: bool,
    jobs: usize,
    typesdata: bool,
    kinds: Option<Vec<String>>,
    ratchet: Option<PathBuf>,
    update: Option<PathBuf>,
    dyigo: PathBuf,
    tests: Vec<String>,
}

struct TestResult {
    name: String,
    kind: String,
    verdict: Verdict,
    why: String,
}

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2)
}

fn options() -> Options {
    let mut o = Options {
        verbose: false, jobs: std::thread::available_parallelism().map_or(4, |n| n.get()), typesdata: false, kinds: None,
        ratchet: None, update: None, dyigo: std::env::current_exe().unwrap().with_file_name("dyigo"), tests: vec![],
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut next = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "-v" => o.verbose = true,
            "-j" => o.jobs = next().parse().unwrap_or_else(|_| usage()),
            "--typesdata" => o.typesdata = true,
            "--typesdata-child" => typesdata::child(Path::new(&next()), &next()),
            "--kind" => o.kinds = Some(next().split(',').filter(|k| *k != "all").map(Into::into).collect()).filter(|k: &Vec<_>| !k.is_empty()),
            "--ratchet" => o.ratchet = Some(next().into()),
            "--update" => o.update = Some(next().into()),
            "--dyigo" => o.dyigo = next().into(),
            t if !t.starts_with('-') => o.tests.push(t.into()),
            _ => usage(),
        }
    }
    o
}

fn main() {
    let o = options();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let goroot = root.join("reference/go");
    let mut tests = if o.typesdata { typesdata::list(&goroot.join("src")) } else { test_files(&goroot.join("test")) };
    assert!(!tests.is_empty(), "no tests found; run git submodule update --init");
    if !o.tests.is_empty() {
        let all = tests.clone();
        tests.retain(|t| o.tests.iter().any(|w| if all.contains(w) { t == w } else { t.contains(w.as_str()) }));
        if tests.is_empty() {
            eprintln!("no tests match");
            std::process::exit(2);
        }
    }

    let na = not_applicable(&fs::read_to_string(root.join("tests/not-applicable.txt")).unwrap_or_default());
    let tmp = std::env::temp_dir().join(format!("dyigo-testdir-{}", std::process::id()));
    fs::create_dir(&tmp).unwrap();
    let (next, results) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..o.jobs.max(1) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(t) = tests.get(i) else { return };
                let r = if let Some(why) = na.get(t) {
                    Some(TestResult { name: t.clone(), kind: "individual".into(), verdict: Verdict::NA, why: why.clone() })
                } else if o.typesdata {
                    let (verdict, why) = typesdata::run(&goroot, t, &tmp.join(i.to_string()));
                    let kind = t.rsplit('/').nth(1).unwrap_or("").into();
                    Some(TestResult { name: t.clone(), kind, verdict, why })
                } else {
                    run_test(&o, &goroot.join("test"), t, &tmp.join(i.to_string()))
                };
                results.lock().unwrap().extend(r);
            });
        }
    });
    // A timeout may only mean that the machine was busy. Such tests run again
    // alone; it is always reported, because it can also be a rare hang.
    for r in results.lock().unwrap().iter_mut().filter(|r| r.verdict == Verdict::Fail && r.why.ends_with("timeout") && !o.typesdata) {
        if let Some(again) = run_test(&o, &goroot.join("test"), &r.name, &tmp.join("again")) {
            let ok = again.verdict == Verdict::Pass;
            println!("timeout     {}: {} when run alone", r.name, if ok { "passes" } else { "fails" });
            (r.verdict, r.why) = (again.verdict, again.why);
        }
    }
    fs::remove_dir_all(&tmp).unwrap();
    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.name.cmp(&b.name));
    report(&o, &results);
    if o.typesdata {
        check_known_failures(&results);
    }
}

/// Tests of the type checker that fail for a known reason. There is no ratchet file for
/// them, since all others must pass.
const TYPESDATA_FAILURES: [&str; 0] = [];

/// Exits with status 1 if another test fails, or if one of these passes now.
fn check_known_failures(results: &[TestResult]) {
    let known = |r: &TestResult| TYPESDATA_FAILURES.contains(&r.name.as_str());
    let unexpected: Vec<_> = results.iter().filter(|r| (r.verdict == Verdict::Fail) != known(r)).collect();
    for r in &unexpected {
        println!("{}: {}", if known(r) { "passes now; remove it from the known failures" } else { "unexpected failure" }, r.name);
    }
    if !unexpected.is_empty() {
        std::process::exit(1);
    }
    println!("no unexpected failures");
}

/// `None` if the kind of the test is not selected.
fn run_test(o: &Options, dir: &Path, name: &str, tmp: &Path) -> Option<TestResult> {
    let path = dir.join(name);
    let src = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let recipe = Recipe::parse(&String::from_utf8_lossy(&src));
    let kind = match &recipe {
        Ok(r) => r.action.clone(),
        Err(_) => recipe::action(&String::from_utf8_lossy(&src)),
    };
    if o.kinds.as_ref().is_some_and(|k| !k.contains(&kind)) {
        return None;
    }
    let (verdict, why) = match recipe {
        Ok(recipe) => run::Test { dyigo: &o.dyigo, dir, name, tmp, recipe: &recipe }.run(),
        Err(e) => e,
    };
    Some(TestResult { name: name.into(), kind, verdict, why })
}

fn report(o: &Options, results: &[TestResult]) {
    for r in results {
        if o.verbose || r.verdict == Verdict::Fail {
            let why = if o.verbose { r.why.replace('\n', "\n\t") } else { r.why.lines().next().unwrap_or("").into() };
            println!("{:<11} {}\t{why}", format!("{:?}", r.verdict).to_uppercase(), r.name);
        }
    }

    const COLUMNS: [(Verdict, &str); 5] = [
        (Verdict::Pass, "pass"), (Verdict::Fail, "fail"), (Verdict::Unsupported, "unsupported"), (Verdict::Skip, "skipped"),
        (Verdict::NA, "na"),
    ];
    let mut kinds: BTreeMap<&str, Vec<Verdict>> = BTreeMap::new();
    for r in results {
        kinds.entry(&r.kind).or_default().push(r.verdict);
    }
    let all: Vec<Verdict> = results.iter().map(|r| r.verdict).collect();
    println!("{:<20} {:>6} {}", "kind", "tests", COLUMNS.map(|c| format!("{:>11}", c.1)).join(" "));
    for (kind, v) in kinds.iter().map(|(k, v)| (*k, v)).chain([("total", &all)]) {
        let counts = COLUMNS.map(|c| format!("{:>11}", v.iter().filter(|x| **x == c.0).count()));
        println!("{kind:<20} {:>6} {}", v.len(), counts.join(" "));
    }

    let passed: BTreeSet<String> = results.iter().filter(|r| r.verdict == Verdict::Pass).map(|r| r.name.clone()).collect();
    let read = |p: &Path| -> BTreeSet<String> { fs::read_to_string(p).unwrap_or_default().lines().map(Into::into).collect() };
    if let Some(p) = &o.ratchet {
        let listed = read(p);
        let lost: Vec<_> = results.iter().map(|r| &r.name).filter(|n| listed.contains(*n) && !passed.contains(*n)).collect();
        if !lost.is_empty() {
            println!("regressions:");
            lost.iter().for_each(|n| println!("  {n}"));
            std::process::exit(1);
        }
        println!("ratchet holds");
    }
    if let Some(p) = &o.update {
        let all: Vec<_> = read(p).union(&passed).cloned().collect();
        println!("{}: {} tests", p.display(), all.len());
        fs::write(p, all.join("\n") + "\n").unwrap();
    }
}

fn test_files(root: &Path) -> Vec<String> {
    let mut out = vec![];
    for d in DIRS {
        for e in fs::read_dir(root.join(d)).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".go") && !name.starts_with('.') {
                out.push(if d == "." { name } else { format!("{d}/{name}") });
            }
        }
    }
    out.sort();
    out
}

/// Lines with a test and the reason why it does not apply to dyigo; `#` starts a comment.
fn not_applicable(text: &str) -> BTreeMap<String, String> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines.map(|l| l.split_once(char::is_whitespace).map_or((l.into(), String::new()), |(t, why)| (t.into(), why.trim().into()))).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn not_applicable() {
        let m = super::not_applicable("# c\n\na/x.go  because of y\nz.go\n");
        assert_eq!((m.len(), &m["a/x.go"][..], &m["z.go"][..]), (2, "because of y", ""));
    }
}
