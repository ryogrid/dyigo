//! Runs the official tests of reference/go/test (design/07-testing.md).
//! Oracle: src/cmd/internal/testdir/testdir_test.go. M1 covers `// run`.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: dyigo-testdir [-v] [-j n] [--ratchet file | --update file] [test.go ...]

Without arguments runs all `// run` tests. --ratchet fails if a listed test does
not pass; --update adds newly passing tests to the file.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verdict {
    Pass,
    Fail,
    Unsupported,
    Skip,
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let test_dir = root.join("reference/go/test");
    let dyigo = std::env::current_exe().unwrap().with_file_name("dyigo");
    let (mut verbose, mut jobs) = (false, std::thread::available_parallelism().map_or(4, |n| n.get()));
    let (mut ratchet, mut update, mut tests): (Option<PathBuf>, Option<PathBuf>, Vec<String>) = (None, None, vec![]);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut next = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "-v" => verbose = true,
            "-j" => jobs = next().parse().unwrap_or_else(|_| usage()),
            "--ratchet" => ratchet = Some(next().into()),
            "--update" => update = Some(next().into()),
            t if t.ends_with(".go") => tests.push(t.into()),
            _ => usage(),
        }
    }
    if tests.is_empty() {
        let mut found = vec![];
        walk(&test_dir, &mut found);
        tests = found
            .iter()
            .filter(|p| recipe(&fs::read_to_string(p).unwrap_or_default()).is_some_and(|r| r[0] == "run"))
            .map(|p| p.strip_prefix(&test_dir).unwrap().display().to_string())
            .collect();
        tests.sort();
    }
    assert!(!tests.is_empty(), "no tests found; run git submodule update --init");

    let tmp = std::env::temp_dir().join(format!("dyigo-testdir-{}", std::process::id()));
    fs::create_dir(&tmp).unwrap();
    let (next, results) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(t) = tests.get(i) else { return };
                let (v, why) = run(&dyigo, &test_dir, t, &tmp.join(i.to_string()));
                results.lock().unwrap().push((t.clone(), v, why));
            });
        }
    });
    fs::remove_dir_all(&tmp).unwrap();

    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    for (t, v, why) in &results {
        if verbose || *v == Verdict::Fail {
            println!("{:<11} {t}\t{why}", format!("{v:?}").to_uppercase());
        }
    }
    let count = |v| results.iter().filter(|r| r.1 == v).count();
    println!(
        "{} tests: {} pass, {} fail, {} unsupported, {} skipped",
        results.len(), count(Verdict::Pass), count(Verdict::Fail), count(Verdict::Unsupported), count(Verdict::Skip)
    );
    let passed: BTreeSet<String> = results.iter().filter(|r| r.1 == Verdict::Pass).map(|r| r.0.clone()).collect();
    let read = |p: &Path| -> BTreeSet<String> { fs::read_to_string(p).unwrap_or_default().lines().map(Into::into).collect() };
    if let Some(p) = ratchet {
        let lost: Vec<_> = read(&p).into_iter().filter(|t| tests.contains(t) && !passed.contains(t)).collect();
        if !lost.is_empty() {
            println!("regressions:\n  {}", lost.join("\n  "));
            std::process::exit(1);
        }
        println!("ratchet holds");
    }
    if let Some(p) = update {
        let all: Vec<_> = read(&p).union(&passed).cloned().collect();
        println!("{}: {} tests", p.display(), all.len());
        fs::write(p, all.join("\n") + "\n").unwrap();
    }
}

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        // Directories named x.dir hold the packages of multi-file tests.
        if p.is_dir() && p.extension().is_none() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "go") {
            out.push(p);
        }
    }
}

/// The words of the execution recipe, e.g. `// run -gcflags=-l`.
fn recipe(src: &str) -> Option<Vec<String>> {
    let first = src.lines().find(|l| !l.trim().is_empty() && !l.starts_with("//go:build"))?;
    let words: Vec<String> = first.strip_prefix("//")?.split_whitespace().map(Into::into).collect();
    (!words.is_empty()).then_some(words)
}

/// Evaluates a build constraint for linux/amd64.
fn constraint(e: &str) -> bool {
    fn or(t: &mut std::iter::Peekable<std::vec::IntoIter<String>>) -> bool {
        let mut v = and(t);
        while t.next_if_eq("||").is_some() {
            v |= and(t);
        }
        v
    }
    fn and(t: &mut std::iter::Peekable<std::vec::IntoIter<String>>) -> bool {
        let mut v = not(t);
        while t.next_if_eq("&&").is_some() {
            v &= not(t);
        }
        v
    }
    fn not(t: &mut std::iter::Peekable<std::vec::IntoIter<String>>) -> bool {
        match t.next().as_deref() {
            Some("!") => !not(t),
            Some("(") => {
                let v = or(t);
                t.next();
                v
            }
            Some(w) => matches!(w, "linux" | "amd64" | "unix" | "gc" | "cgo") || w.starts_with("go1."),
            None => false,
        }
    }
    let spaced = e.replace('!', " ! ").replace('(', " ( ").replace(')', " ) ");
    or(&mut spaced.split_whitespace().map(String::from).collect::<Vec<_>>().into_iter().peekable())
}

fn run(dyigo: &Path, dir: &Path, test: &str, tmp: &Path) -> (Verdict, String) {
    let path = dir.join(test);
    let src = match fs::read(&path) {
        Ok(s) => String::from_utf8_lossy(&s).into_owned(),
        Err(e) => return (Verdict::Fail, e.to_string()),
    };
    if let Some(c) = src.lines().find_map(|l| l.strip_prefix("//go:build ")) {
        if !constraint(c) {
            return (Verdict::Skip, format!("constraint {c}"));
        }
    }
    let Some(recipe) = recipe(&src) else { return (Verdict::Skip, "no recipe".into()) };
    if recipe[0] != "run" {
        return (Verdict::Unsupported, format!("recipe {}", recipe[0]));
    }
    if recipe[1..].iter().any(|a| a.starts_with('-')) {
        return (Verdict::Unsupported, format!("flags {}", recipe[1..].join(" ")));
    }
    fs::create_dir(tmp).unwrap();
    let r = compile_and_run(dyigo, dir, &path, &recipe[1..], tmp);
    let _ = fs::remove_dir_all(tmp);
    r
}

fn compile_and_run(dyigo: &Path, dir: &Path, path: &Path, args: &[String], tmp: &Path) -> (Verdict, String) {
    let exe = tmp.join("test.exe");
    let first = |s: &str| s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
    let (status, out) = output(Command::new(dyigo).arg("build").arg("-o").arg(&exe).arg(path), tmp, 60);
    match status {
        Some(s) if s.success() => {}
        Some(_) if out.contains(": unsupported: ") => {
            return (Verdict::Unsupported, out.split("unsupported: ").nth(1).map(first).unwrap_or_default())
        }
        Some(_) => return (Verdict::Fail, format!("compile: {}", out.lines().find(|l| l.contains("panicked")).map(|l| l.to_string() + " " + out.lines().skip_while(|x| *x != l).nth(1).unwrap_or("")).unwrap_or_else(|| first(&out)))),
        None => return (Verdict::Fail, "compile: timeout".into()),
    }
    let (status, got) = output(Command::new(&exe).args(args).current_dir(dir), tmp, 30);
    let want = fs::read(path.with_extension("out")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    match status {
        None => (Verdict::Fail, "run: timeout".into()),
        Some(s) if !s.success() => {
            let s = s.code().map_or_else(|| format!("signal {}", s.signal().unwrap_or(0)), |c| format!("exit {c}"));
            let line = got.lines().find(|l| l.starts_with("panic") || l.starts_with("fatal")).map(String::from);
            (Verdict::Fail, format!("run: {s}: {}", line.unwrap_or_else(|| first(&got))))
        }
        Some(_) if got != want => {
            let d = got.lines().zip(want.lines()).find(|(a, b)| a != b);
            (Verdict::Fail, d.map_or("run: output length differs".into(), |(a, b)| format!("run: got {a:?}, want {b:?}")))
        }
        Some(_) => (Verdict::Pass, String::new()),
    }
}

/// Runs a command with stdout and stderr combined; `None` is a timeout.
fn output(cmd: &mut Command, tmp: &Path, secs: u64) -> (Option<ExitStatus>, String) {
    let log = tmp.join("log");
    let f = fs::File::create(&log).unwrap();
    // Its own process group, so that a timeout also ends child processes.
    cmd.stdin(Stdio::null()).stdout(f.try_clone().unwrap()).stderr(f).process_group(0);
    let mut child = cmd.spawn().unwrap_or_else(|e| panic!("cannot run {cmd:?}: {e}; build the whole workspace first"));
    let status = wait(&mut child, Duration::from_secs(secs));
    (status, String::from_utf8_lossy(&fs::read(&log).unwrap()).into_owned())
}
fn wait(c: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(s) = c.try_wait().unwrap() {
            return Some(s);
        }
        if start.elapsed() > limit {
            let _ = Command::new("kill").args(["-9", &format!("-{}", c.id())]).status();
            let _ = c.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn constraints() {
        assert!(super::constraint("linux && !windows"));
        assert!(super::constraint("(arm64 || amd64) && cgo"));
        assert!(!super::constraint("wasm || !gc"));
    }
}
