//! The `dyigo` command.

use dyigo_load::{Loader, Source};
use dyigo_syntax::{ast::Decl, Error, SourceMap};
use dyigo_types2::{Checker, Config};
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

const USAGE: &str = "usage: dyigo <command> [flags] files.go | directory

commands:
  check      parse and type check
  build      compile to an executable
  run        compile and run
  emit-llvm  print the LLVM IR (after optimisation, unless -O0)

flags:
  -O0                  no optimisation
  -o file              output file (build)
  -lang=go1.N          language version
  -tags=a,b            additional build tags
  -I path=dir|a.go,..  where to find the package of an import path";

struct Options {
    files: Vec<PathBuf>,
    dir: Option<PathBuf>,
    out: Option<PathBuf>,
    opt: dyigo_llvm::OptLevel,
    lang: String,
    tags: Vec<String>,
    extra: Vec<(String, Source)>,
    /// All functions must have bodies.
    complete: bool,
}

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("dyigo: {msg}");
    exit(1)
}

fn main() {
    // Deeply nested programs need more than the default stack.
    let t = std::thread::Builder::new().stack_size(1 << 30).spawn(run).unwrap_or_else(|e| fail(e));
    if t.join().is_err() {
        exit(2); // the panic message has been printed
    }
}

fn run() {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let mut o = Options {
        files: vec![], dir: None, out: None, opt: dyigo_llvm::OptLevel::Default, lang: "go1.27".into(), tags: vec![], extra: vec![], complete: false,
    };
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| fail(format!("{a} needs an argument")));
        match a.as_str() {
            "-complete" => o.complete = true,
            "-O0" => o.opt = dyigo_llvm::OptLevel::None,
            "-o" => o.out = Some(value().into()),
            "-I" => {
                let v = value();
                let (path, src) = v.split_once('=').unwrap_or_else(|| fail("-I needs path=source"));
                let src = if src.ends_with(".go") { Source::Files(src.split(',').map(Into::into).collect()) } else { Source::Dir(src.into()) };
                o.extra.push((path.into(), src));
            }
            f if f.starts_with("-lang=") => o.lang = f[6..].into(),
            f if f.starts_with("-tags=") => o.tags.extend(f[6..].split(',').map(Into::into)),
            f if f.ends_with(".go") => o.files.push(f.into()),
            f if !f.starts_with('-') && Path::new(f).is_dir() => o.dir = Some(f.into()),
            _ => fail(format!("unknown argument {a}\n{USAGE}")),
        }
    }
    if o.files.is_empty() && o.dir.is_none() {
        eprintln!("{USAGE}");
        exit(2);
    }
    match cmd.as_str() {
        "check" => {
            check(&o, false);
        }
        "emit-llvm" => {
            let ir = front_end(&o);
            match dyigo_llvm::compile("main", &ir, o.opt, None, true) {
                Ok(t) => print!("{}", t.unwrap()),
                Err(e) => fail(format!("internal compiler error: {e}\n{ir}")),
            }
        }
        "build" => {
            let out = o.out.clone().unwrap_or_else(|| o.files.first().or(o.dir.as_ref()).unwrap().file_stem().unwrap().into());
            build(&o, &out);
        }
        "run" => {
            let dir = TempDir::new();
            let exe = dir.0.join("main");
            build(&o, &exe);
            let status = Command::new(&exe).status().unwrap_or_else(|e| fail(e));
            drop(dir);
            match status.code() {
                Some(0) => {}
                Some(c) => {
                    eprintln!("exit status {c}");
                    exit(1)
                }
                None => fail(status),
            }
        }
        _ => fail(format!("unknown command {cmd:?}\n{USAGE}")),
    }
}

fn report(map: &SourceMap, mut errs: Vec<Error>) -> ! {
    // As cmd/compile/internal/base does: sorted, without repetitions, and
    // only one syntax error per line.
    errs.sort_by(|a, b| (a.pos, &a.msg).cmp(&(b.pos, &b.msg)));
    let (mut seen, mut lines) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    for e in errs {
        if e.pos != 0 {
            let p = map.position(e.pos);
            let line = (p.file, p.line);
            if e.msg.starts_with("syntax error") && !lines.insert(line.clone()) || !seen.insert((line, e.msg.clone())) {
                continue;
            }
        }
        if e.pos == 0 { eprintln!("dyigo: {}", e.msg) } else { eprintln!("{}: {}", map.position(e.pos), e.msg) }
    }
    exit(1)
}

/// The directory of the standard library's sources.
fn goroot() -> PathBuf {
    std::env::var_os("DYIGO_GOROOT").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/go"), Into::into)
}

/// Loads and checks the program. `build` if code is to be generated.
fn check(o: &Options, build: bool) -> (Checker, Vec<dyigo_lower::Package>) {
    let mut l = Loader::new(goroot());
    l.go_version = o.lang.clone();
    l.local_prefix = Some("test".into());
    for t in &o.tags {
        l.tags.set(t, true);
    }
    l.extra.extend(o.extra.iter().cloned());
    let mut program = match &o.dir {
        Some(d) => {
            let d = d.canonicalize().unwrap_or_else(|e| fail(e));
            if let Some(m) = d.ancestors().find(|m| m.join("go.mod").exists()) {
                l.set_module(m).unwrap_or_else(|e| fail(e));
            }
            l.load_dir(&d)
        }
        None => l.load_files(&o.files),
    };
    let map = l.source_map.clone();
    let mut errs = std::mem::take(&mut program.syntax_errors);
    for f in program.packages.iter().filter(|p| !p.in_std).flat_map(|p| &p.files) {
        errs.extend(dyigo_syntax::branches::check_branches(f, &map.borrow()));
    }
    // Other errors found by the parser do not keep the oracle from type checking.
    if errs.iter().any(|e| e.msg.starts_with("syntax error")) {
        report(&map.borrow(), errs);
    }
    if build {
        // Their checks would succeed, but the library needs the runtime of M3.
        for p in program.packages.iter().filter(|p| !p.in_std) {
            for (i, pos) in p.files.iter().flat_map(|f| f.imports.iter().zip(&f.import_paths)) {
                let path = p.imports.get(&i.path).unwrap_or(&i.path);
                if program.package(path).is_some_and(|q| q.in_std) {
                    errs.push(Error { pos: *pos, msg: format!("unsupported: import {:?}", i.path) });
                }
            }
        }
        if !errs.is_empty() {
            report(&map.borrow(), errs);
        }
    }
    let mut c = Checker::new(Config { ignore_branch_errors: true, ..Config::default() }, map.clone());
    let mut out = vec![];
    for p in program.packages {
        c.conf.go_version = p.go_version.clone();
        c.import_map = p.imports.clone().into_iter().collect();
        let path = if p.name == "main" || p.path == "command-line-arguments" { p.name.clone() } else { p.path.clone() };
        let r = c.check_package(&path, p.files.clone());
        errs.extend(p.files.iter().flat_map(|f| f.check_errors.iter().cloned()));
        out.push(dyigo_lower::Package { id: r.pkg, files: p.files, init_order: r.init_order });
    }
    for e in &c.errors {
        let mut msg = e.msg.clone();
        if msg.split(" requires go").nth(1).or(msg.split(": requires go").nth(1)).is_some_and(|r| r.ends_with(" or later")) {
            // Say where the version comes from (noder/irgen.go).
            let file = out.iter().flat_map(|p| &p.files).filter(|f| f.pos <= e.pos).max_by_key(|f| f.pos);
            msg += &match file {
                Some(f) if !f.go_version.is_empty() => format!(" (file declares //go:build {})", f.go_version),
                _ => format!(" (-lang was set to {}; check go.mod)", o.lang),
            };
        }
        errs.push(Error { pos: e.pos, msg });
    }
    if o.complete {
        // Only the package itself, not those it imports.
        for f in &out.last().unwrap().files {
            for d in &f.decls {
                let Decl::Func(d) = d else { continue };
                let linked = || f.directives.iter().any(|x| x.text.split_whitespace().nth(1) == Some(&d.name.name) && x.text.starts_with("//go:linkname"));
                if d.body.is_none() && !linked() {
                    errs.push(Error { pos: d.pos, msg: "missing function body".into() });
                }
            }
        }
    }
    if !errs.is_empty() {
        report(&map.borrow(), errs);
    }
    if build {
        let main = &out.last().unwrap().id;
        let scope = c.package(*main).scope;
        if c.package(*main).name != "main" {
            fail("not a main package");
        }
        if c.scope_lookup(scope, "main").is_nil() {
            let pos = out.last().unwrap().files[0].package.pos;
            report(&map.borrow(), vec![Error { pos, msg: "function main is undeclared in the main package".into() }]);
        }
    }
    (c, out)
}

fn front_end(o: &Options) -> String {
    let (mut c, pkgs) = check(o, true);
    match dyigo_lower::lower(&mut c, &pkgs) {
        Ok(p) => dyigo_emit::emit(p),
        Err(e) => report(&c.source.borrow(), e),
    }
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> TempDir {
        let nanos = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("dyigo-{}-{nanos}", std::process::id()));
        std::fs::create_dir(&d).unwrap_or_else(|e| fail(e));
        TempDir(d)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn build(o: &Options, out: &Path) {
    let ir = front_end(o);
    let dir = TempDir::new();
    let obj = dir.0.join("main.o");
    if let Err(e) = dyigo_llvm::compile("main", &ir, o.opt, Some(&obj), false) {
        drop(dir);
        fail(format!("internal compiler error: {e}"));
    }
    // The runtime library is installed next to the compiler.
    let rt = std::env::var_os("DYIGO_RT").map(PathBuf::from).unwrap_or_else(|| {
        std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("libdyigo_rt.a"))).unwrap_or_default()
    });
    if !rt.exists() {
        drop(dir);
        fail(format!("runtime library {} not found; build the whole workspace first", rt.display()));
    }
    let r = Command::new("cc")
        .args(["-fuse-ld=lld", "-no-pie", "-Wl,-z,now", "-Wl,--gc-sections", "-o"])
        .arg(out)
        .arg(&obj)
        .arg(&rt)
        .args(["-lpthread", "-lm", "-ldl"])
        .output();
    drop(dir);
    match r {
        Ok(r) if r.status.success() => {}
        Ok(r) => fail(format!("link failed:\n{}", String::from_utf8_lossy(&r.stderr))),
        Err(e) => fail(format!("cannot run cc: {e}")),
    }
}
