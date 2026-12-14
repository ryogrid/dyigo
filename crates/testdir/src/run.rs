//! Executes the recipes by means of the `dyigo` command:
//!
//!     dyigo check [-lang=go1.N] [-I path=file,file...]... files...
//!     dyigo build [-lang=go1.N] [-I path=file,file...]... -o exe files...|dir
//!
//! `check` prints errors as `file:line:col: msg` and then exits with status 1.

use crate::errorcheck::{self, Source};
use crate::recipe::{Recipe, Verdict};
use dyigo_syntax::ast::Decl;
use std::fs;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const COMPILE_SECS: u64 = 180;
const RUN_SECS: u64 = 30;

type Outcome<T> = Result<T, (Verdict, String)>;

fn fail<T>(msg: impl Into<String>) -> Outcome<T> {
    Err((Verdict::Fail, msg.into()))
}
fn io<T>(r: std::io::Result<T>, what: &Path) -> Outcome<T> {
    r.or_else(|e| fail(format!("{}: {e}", what.display())))
}

/// A package of a x.dir directory.
struct DirPkg {
    /// "test/" and the name of the first file, as imported by the others.
    path: String,
    main: bool,
    files: Vec<PathBuf>,
}

pub struct Test<'a> {
    pub dyigo: &'a Path,
    /// reference/go/test
    pub dir: &'a Path,
    /// Relative to `dir`.
    pub name: &'a str,
    /// A directory for this test, which does not exist yet.
    pub tmp: &'a Path,
    pub recipe: &'a Recipe,
}

impl Test<'_> {
    pub fn run(&self) -> (Verdict, String) {
        if let Err(e) = fs::create_dir(self.tmp) {
            return (Verdict::Fail, e.to_string());
        }
        let r = self.execute();
        let _ = fs::remove_dir_all(self.tmp);
        r.map_or_else(|e| e, |()| (Verdict::Pass, String::new()))
    }

    fn execute(&self) -> Outcome<()> {
        let r = self.recipe;
        let file = self.dir.join(self.name);
        match &r.action[..] {
            "errorcheck" => self.error_check(&[file], &[], r.want_error),
            "compile" => self.compile(&[file], &[]),
            "compiledir" => {
                let pkgs = self.dir_packages()?;
                pkgs.iter().try_for_each(|p| self.compile(&p.files, &pkgs))
            }
            "errorcheckdir" => {
                let pkgs = self.dir_packages()?;
                pkgs.iter().enumerate().try_for_each(|(i, p)| self.error_check(&p.files, &pkgs, r.want_error && i + 1 == pkgs.len()))
            }
            "errorcheckandrundir" => {
                // The package before the last must fail to compile if an error is wanted.
                let pkgs = self.dir_packages()?;
                for (i, p) in pkgs.iter().enumerate() {
                    self.error_check(&p.files, &pkgs, r.want_error && i + 2 == pkgs.len())?;
                }
                self.run_packages(&pkgs)
            }
            "rundir" => {
                // The last package is the main one; all must compile.
                let pkgs = self.dir_packages()?;
                pkgs.iter().take(pkgs.len() - 1).try_for_each(|p| self.compile(&p.files, &pkgs))?;
                self.run_packages(&pkgs)
            }
            "runindir" => {
                let src = self.test_dir();
                let module = src.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let dir = self.tmp.join("src").join(&module);
                io(copy_dir(&src, &dir), &src)?;
                let go_mod = format!("module {module}\ngo {}\n", r.go_mod_version);
                io(fs::write(dir.join("go.mod"), go_mod), &dir)?;
                let exe = self.build(&[dir.clone()], &[])?;
                self.expect_output(&self.run_exe(&exe, &dir, &[])?)
            }
            "build" => self.compile(&[file], &[]),
            "builddir" | "buildrundir" => {
                let dir = self.test_dir();
                if !files_with(&dir, "s")?.is_empty() {
                    return Err((Verdict::Unsupported, "assembly files".into()));
                }
                let exe = self.build(&files_with(&dir, "go")?, &[])?;
                if r.action == "builddir" {
                    return Ok(());
                }
                self.expect_output(&self.run_exe(&exe, self.tmp, &[])?)
            }
            "buildrun" => {
                let exe = self.build(&[file], &[])?;
                self.expect_output(&self.run_exe(&exe, self.tmp, &r.args)?)
            }
            "run" => {
                let exe = self.build(&self.go_run_files(), &[])?;
                self.expect_output(&self.run_exe(&exe, self.dir, &r.args)?)
            }
            "runoutput" => {
                let generated = self.generate()?;
                // The generated programs are large; compile one at a time.
                static GATE: Mutex<()> = Mutex::new(());
                let _guard = GATE.lock().unwrap_or_else(|e| e.into_inner());
                let exe = self.build(&[generated], &[])?;
                self.expect_output(&self.run_exe(&exe, self.dir, &[])?)
            }
            "errorcheckoutput" => {
                let generated = self.generate()?;
                self.error_check(&[generated], &[], r.want_error)
            }
            a => fail(format!("unimplemented action {a:?}")),
        }
    }

    /// The test and the files that its recipe names.
    fn go_run_files(&self) -> Vec<PathBuf> {
        std::iter::once(self.name).chain(self.recipe.files.iter().map(|f| f.trim_start_matches("./"))).map(|f| self.dir.join(f)).collect()
    }
    /// Runs a program and stores its output as a Go file.
    fn generate(&self) -> Outcome<PathBuf> {
        let exe = self.build(&self.go_run_files(), &[])?;
        let out = self.run_exe(&exe, self.dir, &self.recipe.args)?;
        let path = self.tmp.join("tmp__.go");
        io(fs::write(&path, out), &path)?;
        Ok(path)
    }

    // ---- directories

    /// x.dir for x.go.
    fn test_dir(&self) -> PathBuf {
        self.dir.join(self.name).with_extension("dir")
    }
    /// The packages of the directory, in the order of their first files.
    fn dir_packages(&self) -> Outcome<Vec<DirPkg>> {
        let mut pkgs: Vec<(String, DirPkg)> = vec![];
        for f in files_with(&self.test_dir(), "go")? {
            let src = read(&f)?;
            let Some(name) = package_name(&src) else { return fail(format!("cannot find package name in {}", f.display())) };
            let known = pkgs.iter_mut().find(|p| p.0 == name && !self.recipe.single_file_pkgs);
            if let Some((_, p)) = known {
                p.files.push(f);
                continue;
            }
            let path = format!("test/{}", f.file_stem().unwrap_or_default().to_string_lossy());
            pkgs.push((name.into(), DirPkg { path, main: name == "main", files: vec![f] }));
        }
        if pkgs.is_empty() {
            return fail(format!("no packages in {}", self.test_dir().display()));
        }
        Ok(pkgs.into_iter().map(|p| p.1).collect())
    }
    /// Links the last package and runs it.
    fn run_packages(&self, pkgs: &[DirPkg]) -> Outcome<()> {
        let exe = self.build(&pkgs[pkgs.len() - 1].files, pkgs)?;
        self.expect_output(&self.run_exe(&exe, self.tmp, &self.recipe.args)?)
    }

    // ---- the compiler

    fn command(&self, cmd: &str, files: &[PathBuf], pkgs: &[DirPkg]) -> Command {
        let mut c = Command::new(self.dyigo);
        c.arg(cmd).args(&self.recipe.flags);
        // A main package cannot be imported, nor a package by itself.
        for p in pkgs.iter().filter(|p| !p.main && p.files != files) {
            let list: Vec<_> = p.files.iter().map(|f| f.to_string_lossy()).collect();
            c.arg("-I").arg(format!("{}={}", p.path, list.join(",")));
        }
        c
    }
    fn invoke(&self, mut c: Command) -> Outcome<(bool, String)> {
        let (status, out) = output(&mut c, self.tmp, self.recipe.timeout.unwrap_or(COMPILE_SECS));
        let Some(status) = status else { return fail("compile: timeout") };
        let out = String::from_utf8_lossy(&out).into_owned();
        if status.success() {
            return Ok((true, out));
        }
        if let Some((_, why)) = out.split_once(": unsupported: ") {
            return Err((Verdict::Unsupported, first_line(why)));
        }
        // A crash is not a rejected program.
        let mut lines = out.lines().skip_while(|l| !l.contains("panicked"));
        if let Some(l) = lines.next() {
            return fail(format!("compile: {l} {}", lines.next().unwrap_or("")));
        }
        if let Some(s) = status.signal() {
            return fail(format!("compile: signal {s}"));
        }
        Ok((false, out))
    }

    /// Checks files of one package and matches the errors.
    fn error_check(&self, files: &[PathBuf], pkgs: &[DirPkg], want_error: bool) -> Outcome<()> {
        let mut c = self.command("check", files, pkgs);
        c.args(files);
        let (ok, out) = self.invoke(c)?;
        if ok && want_error {
            return fail(format!("compilation succeeded unexpectedly {}", first_line(&out)));
        }
        if !ok && !want_error {
            return fail(format!("compile: {}", first_line(&out)));
        }
        let texts = files.iter().map(|f| read(f)).collect::<Outcome<Vec<_>>>()?;
        let names: Vec<_> = files.iter().map(|f| (f.to_string_lossy(), f.file_name().unwrap_or_default().to_string_lossy())).collect();
        let sources: Vec<_> = names.iter().zip(&texts).map(|((full, short), text)| Source { full, short, text }).collect();
        errorcheck::check(&out, self.recipe.want_auto, &sources).or_else(fail)
    }

    /// Compiles files of one package: to an executable if they are a complete program,
    /// otherwise only as far as `dyigo check` does.
    fn compile(&self, files: &[PathBuf], pkgs: &[DirPkg]) -> Outcome<()> {
        // Functions without body could not be linked.
        let (mut has_main, mut all_bodies) = (false, true);
        for (i, f) in files.iter().chain(pkgs.iter().flat_map(|p| &p.files)).enumerate() {
            let (file, _) = dyigo_syntax::parse(&io(fs::read(f), f)?, 1, &mut 0);
            for d in &file.decls {
                let Decl::Func(d) = d else { continue };
                all_bodies &= d.body.is_some();
                has_main |= i < files.len() && file.package.name == "main" && d.recv.is_none() && d.name.name == "main";
            }
        }
        if has_main && all_bodies {
            return self.build(files, pkgs).map(drop);
        }
        let mut c = self.command("check", files, pkgs);
        c.args(files);
        match self.invoke(c)? {
            (true, _) => Ok(()),
            (false, out) => fail(format!("compile: {}", first_line(&out))),
        }
    }

    fn build(&self, files: &[PathBuf], pkgs: &[DirPkg]) -> Outcome<PathBuf> {
        let exe = self.tmp.join("a.exe");
        let mut c = self.command("build", files, pkgs);
        c.arg("-o").arg(&exe).args(files);
        match self.invoke(c)? {
            (true, _) => Ok(exe),
            (false, out) => fail(format!("compile: {}", first_line(&out))),
        }
    }

    // ---- the program

    fn run_exe(&self, exe: &Path, dir: &Path, args: &[String]) -> Outcome<Vec<u8>> {
        let mut c = Command::new(exe);
        c.args(args).current_dir(dir);
        if !self.recipe.godebug.is_empty() {
            c.env("GODEBUG", self.recipe.godebug.join(","));
        }
        let (status, out) = output(&mut c, self.tmp, self.recipe.timeout.unwrap_or(RUN_SECS));
        match status {
            None => fail("run: timeout"),
            Some(s) if !s.success() => {
                let out = String::from_utf8_lossy(&out);
                let s = s.code().map_or_else(|| format!("signal {}", s.signal().unwrap_or(0)), |c| format!("exit {c}"));
                let line = out.lines().find(|l| l.starts_with("panic") || l.starts_with("fatal")).map(String::from);
                fail(format!("run: {s}: {}", line.unwrap_or_else(|| first_line(&out))))
            }
            Some(_) => Ok(out),
        }
    }

    /// Compares with the .out file; without one there must be no output.
    fn expect_output(&self, got: &[u8]) -> Outcome<()> {
        let want = fs::read(self.dir.join(self.name).with_extension("out")).unwrap_or_default();
        if got == want {
            return Ok(());
        }
        let (got, want) = (String::from_utf8_lossy(got), String::from_utf8_lossy(&want));
        let d = got.lines().zip(want.lines()).find(|(a, b)| a != b);
        fail(d.map_or("run: output length differs".into(), |(a, b)| format!("run: got {a:?}, want {b:?}")))
    }
}

fn first_line(s: &str) -> String {
    s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_string()
}
fn read(f: &Path) -> Outcome<String> {
    Ok(String::from_utf8_lossy(&io(fs::read(f), f)?).into_owned())
}

/// The name in the package clause; like the oracle's regular expression only for a
/// clause at the start of a line.
fn package_name(src: &str) -> Option<&str> {
    let rest = src.lines().find_map(|l| l.strip_prefix("package "))?;
    let name = &rest[..rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len())];
    (!name.is_empty()).then_some(name)
}

fn files_with(dir: &Path, ext: &str) -> Outcome<Vec<PathBuf>> {
    let entries = io(fs::read_dir(dir), dir)?;
    let mut v: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == ext)).collect();
    v.sort();
    Ok(v)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let path = e?.path();
        let dst = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            copy_dir(&path, &dst)?;
        } else {
            fs::copy(&path, &dst)?;
        }
    }
    Ok(())
}

/// Runs a command with stdout and stderr combined; `None` is a timeout.
pub fn output(cmd: &mut Command, tmp: &Path, secs: u64) -> (Option<ExitStatus>, Vec<u8>) {
    let log = tmp.join("log");
    let f = fs::File::create(&log).unwrap();
    // Its own process group, so that a timeout also ends child processes.
    cmd.stdin(Stdio::null()).stdout(f.try_clone().unwrap()).stderr(f).process_group(0);
    let start = Instant::now();
    let mut child = loop {
        match cmd.spawn() {
            Ok(c) => break c,
            // Other tests may use all permitted threads for a while.
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < Duration::from_secs(60) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => panic!("cannot run {cmd:?}: {e}; build the whole workspace first"),
        }
    };
    let status = wait(&mut child, Duration::from_secs(secs));
    (status, fs::read(&log).unwrap())
}
fn wait(c: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(s) = c.try_wait().unwrap() {
            return Some(s);
        }
        if start.elapsed() > limit {
            let _ = Command::new("kill").args(["-9", "--", &format!("-{}", c.id())]).status();
            let _ = c.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::package_name;

    #[test]
    fn package_names() {
        assert_eq!(package_name("// c\npackage main // x\n"), Some("main"));
        assert_eq!(package_name("package p;import \"x\"\n"), Some("p"));
        assert_eq!(package_name("/* */ package p\n"), None);
    }
}
