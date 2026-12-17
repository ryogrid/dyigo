//! The `dyigo` command.

mod embed;
mod goasm;
mod pool;
mod test;

use dyigo_load::{cgo, Loader, Source};
use dyigo_syntax::{Error, SourceMap};
use dyigo_types2::{Checker, Config};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const USAGE: &str = "usage: dyigo <command> [flags] files.go | directory

commands:
  check      parse and type check
  build      compile to an executable
  run        compile and run
  test       test packages; see dyigo test -h
  escape     print the decisions of the escape analysis; -pkg path for all functions of a package
  inline     print the functions that can be inlined, in the same way
  emit-llvm  print the LLVM IR (after optimisation, unless -O0)

flags:
  -O0                  no optimisation
  -march=v1|..|native  level of x86-64 that the program needs, instead of GOAMD64; native: the
                       processor of this machine. The default is zen3: v3 with instructions for
                       AES, SHA and CLMUL
  -o file              output file (build)
  -lang=go1.N          language version
  -pgo=file            use a CPU profile of the program (pprof); auto, the default: default.pgo in
                       the directory of the main package, if it exists; off: none
  -tags=a,b            additional build tags
  -I path=dir|a.go,..  where to find the package of an import path

Packages may import \"C\" (in the standard library net and os/user, as with gc), unless CGO_ENABLED=0
or, for those two, the tags netgo and osusergo. The environment variables of cmd/go for this (CC,
CGO_CFLAGS, ...) have their meaning.";

#[global_allocator]
static POOL: pool::Pool = pool::Pool;

#[derive(Clone)]
struct Options {
    files: Vec<PathBuf>,
    dir: Option<PathBuf>,
    out: Option<PathBuf>,
    opt: dyigo_llvm::OptLevel,
    /// Level of x86-64, 1 to 4 or ZEN3, and whether to use all features of this processor.
    level: u8,
    native: bool,
    /// A profile, "auto" or "off".
    pgo: String,
    lang: String,
    tags: Vec<String>,
    extra: Vec<(String, Source)>,
    /// All functions must have bodies.
    complete: bool,
    /// Import path of the package whose test program is wanted, instead of `files` or `dir`.
    test: Option<String>,
    /// Only print what the escape analysis decides.
    log_escape: bool,
    /// Only print what can be inlined.
    log_inline: bool,
    /// Import path of a package to be lowered with all its functions.
    library: Option<String>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            files: vec![], dir: None, out: None, opt: dyigo_llvm::OptLevel::Default, level: default_level(), native: false, pgo: "auto".into(), lang: "go1.27".into(), tags: vec![], extra: vec![],
            complete: false, test: None, log_escape: false, log_inline: false, library: None,
        }
    }
}

/// The value of GOAMD64. Oracle: goamd64 in internal/buildcfg/cfg.go.
fn default_level() -> u8 {
    match std::env::var("GOAMD64").as_deref() {
        Err(_) | Ok("") => dyigo_llvm::ZEN3,
        Ok(v) => parse_level(v).unwrap_or_else(|| fail("invalid GOAMD64: must be v1, v2, v3, v4")),
    }
}
fn parse_level(v: &str) -> Option<u8> {
    v.strip_prefix('v')?.parse().ok().filter(|n| (1..=4).contains(n))
}

/// Handles the flags that are common to all commands.
fn flag(o: &mut Options, f: &str) -> bool {
    if let Some(v) = f.strip_prefix("-march=") {
        o.native = v == "native";
        o.level = match v {
            "native" => [4, dyigo_llvm::ZEN3, 3, 2].into_iter().find(|n| dyigo_llvm::has(*n)).unwrap_or(1),
            "zen3" => dyigo_llvm::ZEN3,
            _ => parse_level(v).unwrap_or_else(|| fail("-march must be v1, v2, v3, v4, zen3 or native")),
        };
        return true;
    }
    if let Some(v) = f.strip_prefix("-pgo=") {
        o.pgo = v.into();
        return true;
    }
    match f.strip_prefix("-tags=") {
        Some(t) => o.tags.extend(t.split(',').map(Into::into)),
        None if f == "-O0" => o.opt = dyigo_llvm::OptLevel::None,
        None => return false,
    }
    true
}

impl Options {
    fn profile(&self) -> Option<dyigo_pgo::Profile> {
        let file = match (&*self.pgo, &self.dir) {
            ("off" | "", _) | ("auto", None) => return None,
            ("auto", Some(d)) => Some(d.join("default.pgo")).filter(|f| self.test.is_none() && f.exists())?,
            (f, _) => f.into(),
        };
        let data = std::fs::read(&file).unwrap_or_else(|e| fail(format!("{}: {e}", file.display())));
        let p = dyigo_pgo::Profile::read(&data).unwrap_or_else(|e| fail(format!("{}: error parsing profile: {e}", file.display())));
        Some(p).filter(|p| p.total > 0)
    }
    /// The value of GOAMD64, without the v.
    fn go_level(&self) -> u8 {
        self.level.min(if self.level == dyigo_llvm::ZEN3 { 3 } else { 4 })
    }
    fn target(&self) -> dyigo_llvm::Target {
        if self.native { dyigo_llvm::Target::native(self.opt) } else { dyigo_llvm::Target::level(self.opt, self.level) }
    }
}

/// Output of cgo, which exists only if a package needed it.
static CGO_WORK: OnceLock<PathBuf> = OnceLock::new();

/// Ends the process and removes what it leaves behind.
fn quit(status: i32) -> ! {
    if let Some(d) = CGO_WORK.get() {
        let _ = std::fs::remove_dir_all(d);
    }
    std::process::exit(status)
}

/// With DYIGO_TIMES set, prints the time since the last call, which `what` has taken, and the
/// memory in use.
fn time(what: &str) {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    if std::env::var_os("DYIGO_TIMES").is_some() {
        let now = std::time::Instant::now();
        if let Some(t) = LAST.lock().unwrap().replace(now) {
            let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
            let mb = |key| status.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) >> 10;
            eprintln!("{what:>8} {:6.0} ms, memory {:5} MB, peak {:5} MB", (now - t).as_secs_f64() * 1e3, mb("VmRSS:"), mb("VmHWM:"));
        }
    }
}

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("dyigo: {msg}");
    quit(1)
}

fn main() {
    // Deeply nested programs need more than the default stack.
    let t = std::thread::Builder::new().stack_size(1 << 30).spawn(run).unwrap_or_else(|e| fail(e));
    if t.join().is_err() {
        quit(2); // the panic message has been printed
    }
    quit(0)
}

fn run() {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    if cmd == "test" {
        return test::main(args);
    }
    // Internal: compiles one module (see `compile_apart`).
    if cmd == "llvm-compile" {
        let a: Vec<String> = std::env::args().skip(2).collect();
        let ir = std::fs::read_to_string(&a[1]).unwrap_or_else(|e| fail(e));
        let t = dyigo_llvm::Target::from_args(&a[3..]);
        if let Err(e) = dyigo_llvm::compile(&a[0], ir, &t, Some(Path::new(&a[2])), false) {
            eprintln!("{e}");
            quit(1);
        }
        quit(0);
    }
    let mut o = Options::default();
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| fail(format!("{a} needs an argument")));
        match a.as_str() {
            "-complete" => o.complete = true,
            "-pkg" if matches!(&*cmd, "escape" | "inline") => o.library = Some(value()),
            f if flag(&mut o, f) => {}
            "-o" => o.out = Some(value().into()),
            "-I" => {
                let v = value();
                let (path, src) = v.split_once('=').unwrap_or_else(|| fail("-I needs path=source"));
                let src = if src.ends_with(".go") { Source::Files(src.split(',').map(Into::into).collect()) } else { Source::Dir(src.into()) };
                o.extra.push((path.into(), src));
            }
            f if f.starts_with("-lang=") => o.lang = f[6..].into(),
            f if f.ends_with(".go") => o.files.push(f.into()),
            f if !f.starts_with('-') && Path::new(f).is_dir() => o.dir = Some(f.into()),
            _ => fail(format!("unknown argument {a}\n{USAGE}")),
        }
    }
    if o.files.is_empty() && o.dir.is_none() && o.library.is_none() {
        eprintln!("{USAGE}");
        quit(2);
    }
    match cmd.as_str() {
        "check" => {
            check(&o, false);
        }
        "inline" => {
            o.log_inline = true;
            front_end(&o);
        }
        "escape" => {
            o.log_escape = true;
            front_end(&o);
        }
        "emit-llvm" => {
            let modules = front_end(&o).0;
            for m in (0..modules.len()).map(|i| modules.make(i)) {
                println!("; module {}", m.name);
                match dyigo_llvm::compile(&m.name, m.ir.clone(), &o.target(), None, true) {
                    Ok(t) => print!("{}", t.unwrap()),
                    Err(e) => fail(format!("internal compiler error: {e}\n{}", m.ir)),
                }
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
                    quit(1)
                }
                None => fail(status),
            }
        }
        _ => fail(format!("unknown command {cmd:?}\n{USAGE}")),
    }
}

fn report(map: &SourceMap, errs: Vec<Error>) -> ! {
    print_errors(map, errs);
    quit(1)
}

fn print_errors(map: &SourceMap, mut errs: Vec<Error>) {
    // As cmd/compile/internal/base does: sorted, without repetitions, and
    // only the first syntax error per line.
    let (mut seen, mut lines) = (dyigo_syntax::hash::HashSet::default(), dyigo_syntax::hash::HashSet::default());
    errs.retain(|e| {
        let p = map.position(e.pos);
        let line = (p.file, p.line);
        e.pos == 0 || (!e.msg.starts_with("syntax error") || lines.insert(line.clone())) && seen.insert((line, e.msg.clone()))
    });
    errs.sort_by_key(|e| e.pos);
    for e in errs {
        if e.pos == 0 { eprintln!("dyigo: {}", e.msg) } else { eprintln!("{}: {}", map.position(e.pos), e.msg) }
    }
}

/// The directory of the standard library's sources.
fn goroot() -> PathBuf {
    let dir = std::env::var_os("DYIGO_GOROOT").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/go"), Into::into);
    // Programs see this path in tracebacks and as runtime.GOROOT().
    dir.canonicalize().unwrap_or(dir)
}

/// Our adaptations of the standard library.
fn overlay() -> PathBuf {
    std::env::var_os("DYIGO_OVERLAY").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../overlay"), Into::into)
}

fn loader(o: &Options) -> Loader {
    let mut l = Loader::new(goroot());
    l.go_version = o.lang.clone();
    l.local_prefix = Some("test".into());
    l.set_overlay(&overlay()).unwrap_or_else(|e| fail(e));
    // There is no assembler: use the variants written in Go.
    for t in ["purego", "math_big_pure_go"] {
        l.tags.set(t, true);
    }
    for n in 2..=o.go_level() {
        l.tags.set(&format!("amd64.v{n}"), true);
    }
    // For the overlay.
    l.tags.set("dyigo.zen3", o.level == dyigo_llvm::ZEN3);
    for t in &o.tags {
        l.tags.set(t, true);
    }
    if std::env::var_os("CGO_ENABLED").is_none_or(|v| v != "0") {
        let tool = std::env::var_os("DYIGO_CGO").map(PathBuf::from).unwrap_or_else(|| {
            let tool = "pkg/tool/linux_amd64/cgo";
            let own = goroot().join(tool);
            if own.exists() { own } else { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle").join(tool) }
        });
        let work = CGO_WORK.get_or_init(|| temp_name("dyigo-cgo")).clone();
        l.cgo = Some(cgo::Cgo { tool, work });
    }
    l.extra.extend(o.extra.iter().cloned());
    {
        let d = o.dir.as_deref().unwrap_or(Path::new("."));
        let d = d.canonicalize().unwrap_or_else(|e| fail(e));
        if let Some(m) = d.ancestors().find(|m| m.join("go.mod").exists()) {
            l.set_module(m).unwrap_or_else(|e| fail(e));
        }
    }
    l
}

/// Loads the program that tests a package.
fn load_test(l: &mut Loader, path: &str) -> dyigo_load::Program {
    let mut program = match l.load_test(path) {
        Ok(Some(p)) => p,
        Ok(None) => quit(test::NO_TEST_FILES),
        Err(e) => {
            eprintln!("dyigo: {e}");
            quit(test::SETUP_FAILED)
        }
    };
    let mut errs = std::mem::take(&mut program.import_errors);
    if !errs.is_empty() {
        errs.append(&mut program.syntax_errors);
        print_errors(&l.source_map.borrow(), errs);
        quit(test::SETUP_FAILED)
    }
    program
}

/// Loads and checks the program. `build` if code is to be generated.
fn check(o: &Options, build: bool) -> (Checker, Vec<dyigo_lower::Package>, Vec<cgo::Build>) {
    time("");
    let mut l = loader(o);
    let mut program = match (&o.test, &o.dir) {
        (Some(path), _) => load_test(&mut l, path),
        (None, Some(d)) => l.load_dir(&d.canonicalize().unwrap_or_else(|e| fail(e))),
        (None, None) if o.library.is_some() => l.load_paths(&[o.library.as_deref().unwrap()]),
        (None, None) => l.load_files(&o.files),
    };
    if build && program.package("runtime").is_none() {
        let rt = l.load_paths(&["runtime"]);
        program.syntax_errors.extend(rt.syntax_errors);
        program.import_errors.extend(rt.import_errors);
        // In front, since the order is that of the imports.
        let have: Vec<_> = rt.packages.iter().map(|p| p.path.clone()).collect();
        let rest = std::mem::replace(&mut program.packages, rt.packages);
        program.packages.extend(rest.into_iter().filter(|p| !have.contains(&p.path)));
    }
    let map = l.source_map.clone();
    let mut errs = std::mem::take(&mut program.syntax_errors);
    // Without the package itself there is nothing to check.
    let missing: Vec<_> = program.import_errors.iter().filter(|e| e.pos == 0).cloned().collect();
    if !missing.is_empty() {
        errs.extend(missing);
        report(&map.borrow(), errs);
    }
    for f in program.packages.iter().filter(|p| !p.in_std).flat_map(|p| &p.files) {
        errs.extend(dyigo_syntax::branches::check_branches(f, &map.borrow()));
        errs.extend(dyigo_gccheck::directives(f, &map.borrow()));
    }
    // Other errors found by the parser do not keep the oracle from type checking.
    if errs.iter().any(|e| e.msg.starts_with("syntax error")) {
        report(&map.borrow(), errs);
    }
    time("load");
    let mut c = Checker::new(Config { ignore_branch_errors: true, ..Config::default() }, map.clone());
    let mut out = vec![];
    let std_files: Vec<_> = program.packages.iter().filter(|p| p.in_std).flat_map(|p| &p.files).map(|f| (f.pos, f.eof + 1)).collect();
    // Errors found by the parser end the compilation after the type checker.
    let builds: Vec<_> = program.packages.iter_mut().filter_map(|p| p.cgo.take()).collect();
    goasm::collect(&program.packages);
    let (clean, count) = (errs.is_empty(), program.packages.len());
    for (i, p) in program.packages.into_iter().enumerate() {
        c.conf.go_version = p.go_version.clone();
        c.import_map = p.imports.clone().into_iter().collect();
        // A main package under test is imported by its path.
        let main = (p.name == "main" || p.path == "command-line-arguments") && (o.test.is_none() || i + 1 == count);
        let path = if main { p.name.clone() } else { p.path.clone() };
        c.import_errors.clear();
        for (i, pos) in p.files.iter().flat_map(|f| f.imports.iter().zip(&f.import_paths)).filter(|_| !p.in_std) {
            let not_loaded = || program.import_errors.iter().find(|e| e.pos == *pos).map(|e| e.msg.clone());
            if let Some(msg) = dyigo_gccheck::import_error(&i.path, &p.path).or_else(not_loaded) {
                c.import_errors.insert(i.path.clone(), msg);
            }
        }
        let before = errs.len() + c.errors.len();
        let r = c.check_package(&path, p.files.clone());
        errs.extend(p.files.iter().flat_map(|f| f.check_errors.iter().cloned()));
        let embeds = if build { embed::embeds(&p.dir, &p.files, &mut errs) } else { vec![] };
        if !p.in_std && errs.len() + c.errors.len() == before && clean {
            // Only the package itself must be complete, not those it imports.
            let o = dyigo_gccheck::Options { lang: &p.go_version, complete: o.complete && out.len() + 1 == count };
            errs.extend(dyigo_gccheck::check(&mut c, &p.files, &o));
        }
        out.push(dyigo_lower::Package { id: r.pkg, files: p.files, init_order: r.init_order, embeds });
    }
    for e in &c.errors {
        // Files may lose the use of an import to the overlay.
        if e.msg.ends_with("imported and not used") && std_files.iter().any(|(a, b)| (*a..*b).contains(&e.pos)) {
            continue;
        }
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
    if !builds.is_empty() {
        errs.iter_mut().for_each(|e| e.msg = cgo::readable(&e.msg));
    }
    if !errs.is_empty() {
        report(&map.borrow(), errs);
    }
    if build && o.library.is_none() {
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
    (c, out, builds)
}

/// Frees the checker's data and the syntax trees, which are about half of the memory in use then.
fn free_front_end(c: Checker, pkgs: Vec<dyigo_lower::Package>) {
    let mut files: Vec<_> = pkgs.iter().flat_map(|p| &p.files).map(|f| *f as *const dyigo_syntax::ast::File).collect();
    drop((c, pkgs));
    // Variants of a package for tests share files.
    files.sort();
    files.dedup();
    for f in files {
        // SAFETY: `Loader::add_file` has leaked a box. Only the checker and the packages, which are
        // gone, refer to syntax trees; TIR is made of owned data.
        drop(unsafe { Box::from_raw(f as *mut dyigo_syntax::ast::File) });
    }
}

fn front_end(o: &Options) -> (dyigo_emit::Modules, Vec<cgo::Build>) {
    let (mut c, pkgs, builds) = check(o, true);
    time("check");
    let known = dyigo_emit::intrinsic_names(o.level);
    let source = c.source.clone();
    let profile = o.profile().filter(|_| o.opt != dyigo_llvm::OptLevel::None);
    let asm = goasm::definitions(o).unwrap_or_else(|e| fail(e));
    match dyigo_lower::lower(&mut c, &pkgs, &known, &asm, o.library.is_some()) {
        Ok(mut p) => {
            goasm::variables(&p);
            free_front_end(c, pkgs);
            pool::release();
            time("lower");
            if o.opt != dyigo_llvm::OptLevel::None && !o.log_escape {
                let line = |pos| source.borrow().position(pos).line as i64;
                let hints = profile.as_ref().map(|profile| dyigo_inline::Hints { profile, line: &line });
                let list = dyigo_inline::inline(&mut p, &known, hints);
                if o.log_inline {
                    for (f, cost) in list {
                        let f = &p.funcs[f as usize];
                        println!("{}: {} cost {cost}", source.borrow().position(f.pos), f.name);
                    }
                    quit(0)
                }
                time("inline");
            }
            // cmd/link does this in the oracle.
            if let Some(g) = p.globals.iter_mut().find(|g| g.symbol == "runtime.defaultGOROOT") {
                let root = goroot().canonicalize().unwrap_or_else(|e| fail(e));
                g.init = dyigo_tir::Data::Str(root.into_os_string().into_encoded_bytes());
            }
            if let Some(g) = p.globals.iter_mut().find(|g| g.symbol == "internal/cpu.goamd64") {
                g.init = dyigo_tir::Data::Int(o.go_level().into());
            }
            if o.log_escape {
                let mut log = vec![];
                dyigo_escape::analyze(&mut p, Some(&mut log));
                let map = source.borrow();
                for d in log {
                    println!("{}: {}", map.position(d.pos), d.what);
                }
                quit(0)
            }
            dyigo_escape::analyze(&mut p, None);
            if o.opt != dyigo_llvm::OptLevel::None {
                dyigo_inline::split_loops(&mut p);
            }
            time("escape");
            dyigo_emit::set_optimize(o.opt != dyigo_llvm::OptLevel::None);
            let modules = dyigo_emit::emit(p, source, o.level, profile);
            pool::release();
            time("emit");
            (modules, builds)
        }
        Err(e) => report(&source.borrow(), e),
    }
}

/// A name in the directory for temporary files that nothing else uses.
fn temp_name(prefix: &str) -> PathBuf {
    let nanos = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
    std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()))
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> TempDir {
        let d = temp_name("dyigo");
        std::fs::create_dir(&d).unwrap_or_else(|e| fail(e));
        TempDir(d)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Where objects are kept, by a hash of everything they depend on.
fn cache_dir() -> Option<PathBuf> {
    if std::env::var_os("DYIGO_CACHE").is_some_and(|v| v == "off") {
        return None;
    }
    let base = std::env::var_os("DYIGO_CACHE").or_else(|| std::env::var_os("XDG_CACHE_HOME").map(|d| Path::new(&d).join("dyigo").into()));
    let dir = base.map(PathBuf::from).or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".cache/dyigo")))?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Keeps the cache below 2 GiB by removing the objects used least recently.
/// Looks at it only once an hour.
fn prune_cache(dir: &Path) {
    const LIMIT: u64 = 2 << 30;
    let stamp = dir.join("pruned");
    let age = |m: &std::fs::Metadata| m.modified().ok().and_then(|t| t.elapsed().ok()).unwrap_or_default().as_secs();
    if std::fs::metadata(&stamp).is_ok_and(|m| age(&m) < 3600) || std::fs::write(&stamp, "").is_err() {
        return;
    }
    let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.path(), e.metadata().ok()?))).collect();
    files.retain(|(p, m)| {
        // Left over from an interrupted compilation.
        let stale = p.extension().is_some_and(|x| x == "tmp") && age(m) > 3600;
        if stale {
            let _ = std::fs::remove_file(p);
        }
        !stale && p.extension().is_some_and(|x| x == "o")
    });
    files.sort_by_key(|f| age(&f.1));
    let mut total = 0;
    for (p, m) in files {
        total += m.len();
        if total > LIMIT {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Compiles a module to an object file, or finds it in the cache.
fn object(o: &Options, m: dyigo_emit::Module, cache: Option<&Path>, dir: &Path) -> Result<PathBuf, String> {
    let compile = |ir: String, out: &Path| compile_apart(&m.name, ir, &o.target(), out);
    let Some(cache) = cache else {
        let out = dir.join(format!("{}.o", m.name.replace('/', "_")));
        compile(m.ir, &out)?;
        return Ok(out);
    };
    // FNV-1a with 128 bits. Size and time of the compiler stand for what it does with the text.
    static COMPILER: OnceLock<String> = OnceLock::new();
    let compiler = COMPILER.get_or_init(|| {
        let m = std::env::current_exe().and_then(std::fs::metadata);
        m.map_or(String::new(), |m| format!("{} {:?}", m.len(), m.modified().ok()))
    });
    let head = format!("{} {compiler} {:?}\n", env!("CARGO_PKG_VERSION"), o.target());
    let hash = head.bytes().chain(m.ir.bytes()).fold(0x6c62272e07bb014262b821756295c58du128, |h, b| {
        (h ^ b as u128).wrapping_mul(0x0000000001000000000000000000013b)
    });
    let out = cache.join(format!("{hash:032x}.o"));
    if !out.exists() {
        // Two modules of a program can have the same text, for example none, and be compiled at the same time.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = cache.join(format!("{hash:032x}.{}.{n}.tmp", std::process::id()));
        compile(m.ir, &tmp)?;
        std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
    } else if let Ok(f) = std::fs::File::open(&out) {
        let _ = f.set_modified(std::time::SystemTime::now()); // for prune_cache
    }
    Ok(out)
}

/// Compiles a module in a process of its own (`dyigo llvm-compile`): LLVM 18's pass of implicit checks of nil crashes on some
/// functions (in modules of go-sql-driver/mysql and gohugoio/hugo), and then the module is compiled again without it.
fn compile_apart(name: &str, ir: String, t: &dyigo_llvm::Target, out: &Path) -> Result<(), String> {
    let input = out.with_extension("ll");
    std::fs::write(&input, ir).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let run = |t: &dyigo_llvm::Target| Command::new(&exe).arg("llvm-compile").arg(name).arg(&input).arg(out).args(t.to_args()).output();
    let mut r = run(t).map_err(|e| e.to_string())?;
    if r.status.code().is_none() {
        let mut t = t.clone();
        t.args.push("-enable-implicit-null-checks=false".into());
        if std::env::var_os("DYIGO_TIMES").is_some() {
            eprintln!("  module {name}: LLVM crashed; compiled again without implicit checks of nil");
        }
        r = run(&t).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&input);
    if r.status.success() {
        Ok(())
    } else {
        Err(format!("internal compiler error: module {name}: {}{}", String::from_utf8_lossy(&r.stderr), r.status))
    }
}

/// Keeps the sum of the sizes of modules that are compiled at the same time below a limit. LLVM
/// needs about 12 times the size of their text.
#[derive(Default)]
struct Budget {
    used: std::sync::Mutex<usize>,
    freed: std::sync::Condvar,
}
impl Budget {
    /// Half of the memory available when code generation starts (the least of the machine's and of the limits of the cgroups the
    /// process is in), divided by 12, between 100 and 512 MB of text; `DYIGO_BUDGET_MB` sets it. A limit of 100 MB kept the processors
    /// of a machine with 16 half idle while the large modules of goopg were compiled (design/o4/05-compile-time.md).
    fn limit() -> usize {
        static LIMIT: OnceLock<usize> = OnceLock::new();
        *LIMIT.get_or_init(|| {
            if let Some(mb) = std::env::var("DYIGO_BUDGET_MB").ok().and_then(|v| v.parse::<usize>().ok()) {
                return mb << 20;
            }
            let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
            let kb = info.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.split_whitespace().next()?.parse::<usize>().ok()).unwrap_or(0);
            let mut free = kb * 1024;
            // cgroup v2: every level from the process's up to the root may have a limit.
            let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
            if let Some(path) = cgroup.lines().find_map(|l| l.strip_prefix("0::")) {
                let mut dir = PathBuf::from("/sys/fs/cgroup").join(path.trim_start_matches('/'));
                loop {
                    let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok().and_then(|v| v.trim().parse::<usize>().ok());
                    if let (Some(max), Some(cur)) = (read("memory.max"), read("memory.current")) {
                        free = free.min(max.saturating_sub(cur));
                    }
                    if dir == Path::new("/sys/fs/cgroup") || !dir.pop() {
                        break;
                    }
                }
            }
            (free / 2 / 12).clamp(100 << 20, 512 << 20)
        })
    }
    /// Waits until there is room, or nothing else is compiled.
    fn take(&self, size: usize) -> Part<'_> {
        let mut used = self.freed.wait_while(self.used.lock().unwrap(), |used| *used > 0 && *used + size > Budget::limit()).unwrap();
        *used += size;
        Part(self, size)
    }
}
struct Part<'a>(&'a Budget, usize);
impl Drop for Part<'_> {
    fn drop(&mut self) {
        *self.0.used.lock().unwrap() -= self.1;
        self.0.freed.notify_all();
    }
}

/// Calls `f` for all items in several threads. Returns its results in their order.
fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Result<R, String> + Sync) -> Result<Vec<R>, String> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(vec![]);
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get()).min(items.len());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            let work = || loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(x) = items.get(i) else { break };
                let r = f(x);
                results.lock().unwrap().push((i, r));
            };
            // LLVM recurses deeply on large functions.
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).unwrap_or_else(|e| fail(e));
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|r| r.0);
    results.into_iter().map(|r| r.1).collect()
}

fn build(o: &Options, out: &Path) {
    let (modules, builds) = front_end(o);
    let dir = TempDir::new();
    if let Err(e) = link(o, &modules, &builds, out, &dir.0) {
        drop(dir);
        fail(e);
    }
}

/// Generates code and puts the program together.
fn link(o: &Options, modules: &dyigo_emit::Modules, builds: &[cgo::Build], out: &Path, dir: &Path) -> Result<(), String> {
    let cache = cache_dir();
    if let Some(c) = &cache {
        prune_cache(c);
    }
    // The largest modules first.
    let mut order: Vec<_> = (0..modules.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(modules.size(*i)));
    let budget = Budget::default();
    let started = std::time::Instant::now();
    let times = std::env::var_os("DYIGO_TIMES").is_some();
    let mut objs = parallel(&order, |i| {
        let _part = budget.take(modules.size(*i));
        let t = std::time::Instant::now();
        let m = modules.make(*i);
        let name = m.name.clone();
        // To find the module when LLVM crashes.
        if std::env::var_os("DYIGO_TRACE_MODULES").is_some() {
            eprintln!("  compiling module {name}");
        }
        // To reproduce a crash of LLVM: the text of the module, before optimisation.
        if let Some(dir) = std::env::var_os("DYIGO_DUMP_MODULES") {
            let _ = std::fs::write(Path::new(&dir).join(format!("{}.ll", name.replace('/', "_"))), &m.ir);
        }
        let r = object(o, m, cache.as_deref(), dir);
        // The modules that take long, and when they end: the last ones decide the time of the build.
        if times && t.elapsed().as_secs_f64() > 3.0 {
            eprintln!("  module {name}: {} kB, {:.1} s, done at {:.1} s", modules.size(*i) >> 10, t.elapsed().as_secs_f64(), started.elapsed().as_secs_f64());
        }
        r
    })?;
    objs.sort();
    if times {
        eprintln!("  limit of text compiled at once: {} MB", Budget::limit() >> 20);
    }
    time("compile");
    let foreign = builds.iter().map(|b| b.compile()).collect::<Result<Vec<_>, _>>()?.concat();
    for warnings in parallel(&foreign, |c| c.run())? {
        eprint!("{warnings}");
    }
    objs.extend(foreign.into_iter().map(|c| c.out));
    objs.extend(builds.iter().flat_map(|b| b.objects.iter().cloned()));
    objs.extend(goasm::assemble(o, dir)?);
    // The runtime library is installed next to the compiler.
    let rt = std::env::var_os("DYIGO_RT").map(PathBuf::from).unwrap_or_else(|| {
        std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("libdyigo_rt.a"))).unwrap_or_default()
    });
    if !rt.exists() {
        return Err(format!("runtime library {} not found; build the whole workspace first", rt.display()));
    }
    let order = dir.join("calls");
    if !modules.call_graph.is_empty() {
        let text: String = modules.call_graph.iter().map(|(a, b, n)| format!("{a} {b} {n}\n")).collect();
        std::fs::write(&order, text).map_err(|e| e.to_string())?;
    }
    let linker = if builds.is_empty() { vec!["cc".into()] } else { cgo::linker(builds.iter().any(|b| b.cxx()))? };
    let r = Command::new(&linker[0])
        .args(&linker[1..])
        .args(["-fuse-ld=lld", "-no-pie", "-Wl,-z,now", "-Wl,--gc-sections", "-Wl,-z,nostart-stop-gc", "-o"])
        .arg(out)
        .args(order.exists().then(|| format!("-Wl,--call-graph-ordering-file={},--no-warn-symbol-ordering", order.display())))
        .args(&objs)
        .arg(&rt)
        // For libraries loaded at run time.
        .args(builds.iter().flat_map(|b| &b.exports).map(|e| format!("-Wl,--export-dynamic-symbol={e}")))
        // Those that import others come first, as static libraries need it.
        .args(builds.iter().rev().flat_map(|b| &b.ldflags))
        .args(["-lpthread", "-lm", "-ldl"])
        .output();
    time("link");
    match r {
        Ok(r) if r.status.success() => Ok(()),
        Ok(r) => Err(format!("link failed:\n{}", String::from_utf8_lossy(&r.stderr))),
        Err(e) => Err(format!("cannot run {}: {e}", linker[0])),
    }
}
