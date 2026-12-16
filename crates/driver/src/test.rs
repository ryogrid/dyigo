//! `dyigo test`. Oracle: cmd/go/internal/test/test.go.
//!
//! Every package is compiled by a process of its own (`-one`), which frees its
//! memory and lets packages be compiled in parallel.

use crate::{fail, quit, Options, TempDir};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: dyigo test [flags] packages...

Packages are import paths, directories, patterns with \"...\", or std.

  -v -short -failfast -benchmem            passed to the test program, as in go test
  -run -skip -count -timeout -bench -benchtime -cpu -parallel -shuffle -list
  -args ...        pass everything that follows to the test program
  -c               compile, but do not run
  -o file          name of the executable (-c)
  -j n             number of packages tested at the same time
  --ratchet file   fail if a test listed there does not pass
  --update file    add newly passing tests to the file
  -O0 -tags=a,b    as for build";

/// Exit status of `-one` if the test program cannot be put together.
pub const SETUP_FAILED: i32 = 3;
/// Exit status of `-one` without test files.
pub const NO_TEST_FILES: i32 = 4;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Run,
    Compile,
    /// `-c-check`: only type check. For work on the compiler.
    Check,
}

struct Test {
    mode: Mode,
    jobs: usize,
    /// Flags for processes with `-one`.
    build_flags: Vec<String>,
    /// For the test program.
    args: Vec<String>,
    verbose: bool,
    /// Only some of the tests are run.
    partial: bool,
    /// How long the test program may take before it is killed.
    kill_after: Option<Duration>,
    ratchet: Option<PathBuf>,
    update: Option<PathBuf>,
    tmp: TempDir,
}

#[derive(Default)]
struct Outcome {
    output: String,
    failed: bool,
    passed: Vec<String>,
    /// Tests that were started.
    started: Vec<String>,
    skipped: Vec<String>,
}

pub fn main(args: impl Iterator<Item = String>) {
    let mut t = Test {
        mode: Mode::Run, jobs: std::thread::available_parallelism().map_or(4, |n| n.get()), build_flags: vec![], args: vec![], verbose: false,
        partial: false, kill_after: None, ratchet: None, update: None, tmp: TempDir::new(),
    };
    let (mut o, mut patterns, mut one) = (Options::default(), vec![], false);
    let mut timeout = "10m0s".to_string();
    let mut args = args.map(|a| if a.starts_with("--") { a[1..].to_string() } else { a });
    while let Some(a) = args.next() {
        let (name, mut given) = a.split_once('=').map_or((a.as_str(), None), |(n, v)| (n, Some(v.to_string())));
        let mut value = || given.take().or_else(|| args.next()).unwrap_or_else(|| usage(&format!("{name} needs an argument")));
        match name {
            "-c" => t.mode = Mode::Compile,
            "-c-check" => t.mode = Mode::Check,
            "-one" => one = true,
            "-o" => o.out = Some(value().into()),
            "-j" => t.jobs = value().parse().ok().filter(|n| *n > 0).unwrap_or_else(|| usage("-j needs a number")),
            "-ratchet" => t.ratchet = Some(value().into()),
            "-update" => t.update = Some(value().into()),
            "-O0" | "-tags" => {
                let flag = if name == "-O0" { a.clone() } else { format!("-tags={}", value()) };
                crate::flag(&mut o, &flag);
                t.build_flags.push(flag);
            }
            "-v" | "-short" | "-failfast" | "-benchmem" => {
                t.verbose |= name == "-v" && given.as_deref() != Some("false");
                t.args.push(format!("-test.{}", &a[1..]));
            }
            "-timeout" => timeout = value(),
            "-run" | "-skip" | "-count" | "-bench" | "-benchtime" | "-cpu" | "-parallel" | "-shuffle" | "-list" => {
                t.partial |= matches!(name, "-run" | "-skip" | "-list");
                t.args.push(format!("-test.{}={}", &name[1..], value()));
            }
            "-args" => t.args.extend(args.by_ref()),
            _ if a.starts_with('-') => usage(&format!("unknown flag {a}")),
            _ => patterns.push(a),
        }
    }
    if one {
        let [path] = &patterns[..] else { usage("-one needs one import path") };
        o.test = Some(path.clone());
        match (t.mode, &o.out) {
            (Mode::Compile, Some(out)) => crate::build(&o, out),
            _ => println!("{}", crate::check(&o, false).1.len()),
        }
        return;
    }
    // Not for benchmarks, which the oracle does not limit either.
    let limit = duration(&timeout).unwrap_or_else(|| usage(&format!("invalid duration {timeout:?}")));
    if !t.args.iter().any(|a| a.starts_with("-test.bench=")) && !limit.is_zero() {
        t.kill_after = Some(limit + Duration::from_secs(60).max(limit / 10));
        t.args.insert(0, format!("-test.timeout={timeout}"));
    }
    if patterns.is_empty() {
        patterns.push(".".into());
    }
    let cwd = std::env::current_dir().unwrap_or_else(|e| fail(e));
    o.test = Some(String::new());
    let packages = crate::loader(&o).packages(&patterns, &cwd).unwrap_or_else(|e| fail(e));
    if o.out.is_some() && (packages.len() != 1 || t.mode != Mode::Compile) {
        usage("-o is for -c with a single package");
    }
    let results = t.run_all(&packages, o.out.as_deref());
    let ok = results.iter().all(|r| !r.failed);
    let holds = t.mode != Mode::Run || t.compare(&packages, &results);
    let ratchet = t.ratchet.is_some() && t.mode == Mode::Run;
    drop(t);
    // Known failures do not matter to the ratchet.
    if !holds || !ok && !ratchet {
        quit(1);
    }
}

fn usage(msg: &str) -> ! {
    eprintln!("dyigo: {msg}\n{USAGE}");
    quit(2)
}

impl Test {
    /// Prints the results in the order of the packages.
    fn run_all(&self, packages: &[(String, PathBuf)], out: Option<&Path>) -> Vec<Outcome> {
        let next = AtomicUsize::new(0);
        let state: Mutex<(usize, Vec<Option<Outcome>>)> = Mutex::new((0, packages.iter().map(|_| None).collect()));
        std::thread::scope(|s| {
            for _ in 0..self.jobs.min(packages.len()) {
                s.spawn(|| {
                    while let Some((path, dir)) = packages.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let i = packages.iter().position(|p| p.0 == *path).unwrap();
                        let r = self.run(path, dir, out, i);
                        let (printed, results) = &mut *state.lock().unwrap();
                        results[i] = Some(r);
                        while let Some(Some(r)) = results.get(*printed) {
                            print!("{}", r.output);
                            *printed += 1;
                        }
                    }
                });
            }
        });
        state.into_inner().unwrap().1.into_iter().flatten().collect()
    }

    fn run(&self, path: &str, dir: &Path, out: Option<&Path>, i: usize) -> Outcome {
        let mut r = Outcome::default();
        let exe = match (self.mode, out) {
            (Mode::Compile, Some(o)) => o.into(),
            (Mode::Compile, None) => PathBuf::from(format!("{}.test", path.rsplit('/').next().unwrap())),
            _ => self.tmp.0.join(format!("{i}.test")),
        };
        let start = Instant::now();
        let mut c = Command::new(std::env::current_exe().unwrap_or_else(|e| fail(e)));
        // Several builds run at the same time: each keeps the limit of LLVM's memory of a single one before design/o4/05.
        if std::env::var_os("DYIGO_BUDGET_MB").is_none() {
            c.env("DYIGO_BUDGET_MB", "100");
        }
        c.args(["test", "-one", if self.mode == Mode::Check { "-c-check" } else { "-c" }]).args(&self.build_flags).arg("-o").arg(&exe).arg(path);
        let build = c.output().unwrap_or_else(|e| fail(e));
        let stderr = String::from_utf8_lossy(&build.stderr);
        match build.status.code() {
            Some(0) => r.output += &stderr,
            Some(NO_TEST_FILES) => {
                r.output = format!("?   \t{path}\t[no test files]\n");
                return r;
            }
            code => {
                let what = if code == Some(SETUP_FAILED) { "setup failed" } else { "build failed" };
                r.output = format!("# {path}\n{stderr}FAIL\t{path} [{what}]\n");
                r.failed = true;
                return r;
            }
        }
        match self.mode {
            Mode::Compile => {}
            Mode::Check => {
                let n = String::from_utf8_lossy(&build.stdout);
                r.output += &format!("ok  \t{path}\t{:.3}s\t{} packages\n", start.elapsed().as_secs_f64(), n.trim());
            }
            Mode::Run => {
                self.execute(path, dir, &exe, &mut r);
                let _ = std::fs::remove_file(&exe);
            }
        }
        r
    }

    fn execute(&self, path: &str, dir: &Path, exe: &Path, r: &mut Outcome) {
        // A file, because processes the test leaves behind would keep a pipe open.
        let log = exe.with_extension("log");
        let file = File::create(&log).unwrap_or_else(|e| fail(e));
        let mut c = Command::new(exe);
        c.arg("-test.paniconexit0").args(&self.args);
        let lists = self.ratchet.is_some() || self.update.is_some();
        if lists {
            // Marks the lines that the testing package prints.
            c.args(["-test.v=test2json"]);
        }
        c.current_dir(dir).env("PWD", dir).stdin(Stdio::null());
        // For tests of the runtime that build programs, see overlay/runtime/crash_dyigo_test.go.
        c.env("DYIGO", std::env::current_exe().unwrap_or_default());
        // Tests that run the command go expect that of the distribution.
        let bin = crate::goroot().join("bin");
        if bin.is_dir() {
            let path = std::env::var_os("PATH").unwrap_or_default();
            c.env("PATH", std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&path))).unwrap_or_else(|e| fail(e)));
        }
        c.stdout(file.try_clone().unwrap_or_else(|e| fail(e))).stderr(file);
        let start = Instant::now();
        let mut killed = false;
        let status = c.spawn().and_then(|mut child| loop {
            if let Some(s) = child.try_wait()? {
                break Ok(s);
            }
            if !killed && self.kill_after.is_some_and(|t| start.elapsed() > t) {
                killed = true;
                child.kill()?;
            }
            std::thread::sleep(Duration::from_millis(5));
        });
        let time = start.elapsed().as_secs_f64();
        let mut out = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).into_owned();
        let _ = std::fs::remove_file(&log);
        if lists {
            out = self.events(&out, r);
        }
        r.failed = !status.as_ref().is_ok_and(|s| s.success());
        if !r.failed && !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        let no_tests = out.starts_with("testing: warning: no tests to run\n") || out.contains("\ntesting: warning: no tests to run\n");
        let bench = self.args.iter().any(|a| a.starts_with("-test.bench=") || a.starts_with("-test.list="));
        if r.failed || self.verbose || bench {
            r.output += &out;
        }
        if !r.failed {
            r.output += &format!("ok  \t{path}\t{time:.3}s{}\n", if no_tests { " [no tests to run]" } else { "" });
            return;
        }
        if killed {
            r.output += &format!("*** Test killed: ran too long ({:?}).\n", self.kill_after.unwrap());
        }
        match status {
            Ok(s) if s.code().is_some() && !out.is_empty() => {
                if !out.ends_with('\n') {
                    r.output.push('\n');
                }
            }
            Ok(s) => r.output += &format!("{}\n", s.code().map_or(s.to_string(), |c| format!("exit status {c}"))),
            Err(e) => r.output += &format!("{e}\n"),
        }
        r.output += &format!("FAIL\t{path}\t{time:.3}s\n");
    }

    /// Collects the names of the tests from output with `-test.v=test2json`; returns what
    /// is to be shown of it.
    fn events(&self, out: &str, r: &mut Outcome) -> String {
        let mut shown = String::new();
        for line in out.split_inclusive('\n') {
            // The mark may follow output without a final newline.
            let Some((before, event)) = line.split_once('\x16') else {
                shown += line;
                continue;
            };
            shown += before;
            let top_level = |s: &str| s.split_whitespace().next().filter(|n| !n.contains('/')).map(String::from);
            if let Some(n) = event.strip_prefix("=== RUN ") {
                r.started.extend(top_level(n));
            } else if let Some(n) = event.strip_prefix("--- PASS: ") {
                r.passed.extend(top_level(n));
            } else if let Some(n) = event.strip_prefix("--- SKIP: ") {
                r.skipped.extend(top_level(n));
            }
            let e = event.trim_start();
            if self.verbose || !["=== ", "--- PASS", "--- SKIP"].iter().any(|p| e.starts_with(p)) {
                shown += event;
            }
        }
        shown
    }

    /// Updates and compares the lists of passing tests. Lines are "package test".
    fn compare(&self, packages: &[(String, PathBuf)], results: &[Outcome]) -> bool {
        let lines = |f: fn(&Outcome) -> &Vec<String>| -> BTreeSet<String> {
            packages.iter().zip(results).flat_map(|(p, r)| f(r).iter().map(move |t| format!("{} {t}", p.0))).collect()
        };
        let (passed, started, skipped) = (lines(|r| &r.passed), lines(|r| &r.started), lines(|r| &r.skipped));
        let read = |p: &Path| -> BTreeSet<String> {
            match std::fs::read_to_string(p) {
                Ok(s) => s.lines().map(Into::into).collect(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.update.as_deref() == Some(p) => Default::default(),
                Err(e) => fail(format!("{}: {e}", p.display())),
            }
        };
        let mut holds = true;
        if let Some(p) = &self.ratchet {
            let tested: BTreeMap<&str, ()> = packages.iter().map(|p| (p.0.as_str(), ())).collect();
            let listed = read(p);
            let lost: Vec<_> = listed.difference(&passed).filter(|l| tested.contains_key(l.split(' ').next().unwrap())).collect();
            let lost: Vec<_> = lost.into_iter().filter(|l| !self.partial || started.contains(*l)).collect();
            // Some tests skip themselves for lack of privileges or tools. That is no
            // regression, but has to be seen.
            let (absent, lost): (Vec<_>, Vec<_>) = lost.into_iter().partition(|l| skipped.contains(*l));
            absent.iter().for_each(|n| println!("skipped, though listed: {n}"));
            if lost.is_empty() {
                println!("ratchet holds");
            } else {
                println!("regressions:");
                lost.iter().for_each(|n| println!("  {n}"));
                holds = false;
            }
        }
        if let Some(p) = &self.update {
            let all: Vec<_> = read(p).union(&passed).cloned().collect();
            println!("{}: {} tests", p.display(), all.len());
            std::fs::write(p, all.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap_or_else(|e| fail(format!("{}: {e}", p.display())));
        }
        holds
    }
}

/// time.ParseDuration, without signs.
fn duration(s: &str) -> Option<Duration> {
    let mut rest = s;
    let mut sum = 0.0;
    while !rest.is_empty() && rest != "0" {
        let n = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let unit = &rest[n..][..rest[n..].find(|c: char| c.is_ascii_digit() || c == '.').unwrap_or(rest.len() - n)];
        let scale = match unit {
            "h" => 3600.0,
            "m" => 60.0,
            "s" => 1.0,
            "ms" => 1e-3,
            "us" | "µs" => 1e-6,
            "ns" => 1e-9,
            _ => return None,
        };
        sum += rest[..n].parse::<f64>().ok()? * scale;
        rest = &rest[n + unit.len()..];
    }
    (!s.is_empty()).then(|| Duration::try_from_secs_f64(sum).ok())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        for (s, ms) in [("10m0s", Some(600_000)), ("1.5h", Some(5_400_000)), ("2s500ms", Some(2500)), ("0", Some(0)), ("5", None), ("", None), ("3x", None)] {
            assert_eq!(duration(s).map(|d| d.as_millis()), ms, "{s}");
        }
    }
}
