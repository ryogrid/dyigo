//! The `dyigo` command.

use dyigo_syntax::{parser::parse_file, Error, SourceMap};
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

const USAGE: &str = "usage: dyigo <command> [flags] files.go

commands:
  check      parse and type check
  build      compile to an executable
  run        compile and run
  emit-llvm  print the LLVM IR (after optimisation, unless -O0)

flags:
  -O0        no optimisation
  -o file    output file (build)";

struct Options {
    files: Vec<PathBuf>,
    out: Option<PathBuf>,
    opt: dyigo_llvm::OptLevel,
}

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("dyigo: {msg}");
    exit(1)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let mut o = Options { files: vec![], out: None, opt: dyigo_llvm::OptLevel::Default };
    while let Some(a) = args.next() {
        match a.as_str() {
            "-O0" => o.opt = dyigo_llvm::OptLevel::None,
            "-o" => o.out = Some(args.next().unwrap_or_else(|| fail("-o needs an argument")).into()),
            f if f.ends_with(".go") => o.files.push(f.into()),
            _ => fail(format!("unknown argument {a}\n{USAGE}")),
        }
    }
    if o.files.is_empty() {
        eprintln!("{USAGE}");
        exit(2);
    }
    match cmd.as_str() {
        "check" => {
            front_end(&o);
        }
        "emit-llvm" => {
            let ir = dyigo_codegen::generate(front_end(&o));
            match dyigo_llvm::compile("main", &ir, o.opt, None, true) {
                Ok(t) => print!("{}", t.unwrap()),
                Err(e) => fail(format!("internal compiler error: {e}\n{ir}")),
            }
        }
        "build" => {
            let out = o.out.clone().unwrap_or_else(|| o.files[0].file_stem().unwrap().into());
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

fn front_end(o: &Options) -> dyigo_types::Info {
    let (mut map, mut files, mut id) = (SourceMap::default(), vec![], 0);
    let report = |map: &SourceMap, e: Error| -> ! {
        eprintln!("{}: {}", map.position(e.pos), e.msg);
        exit(1)
    };
    for f in &o.files {
        let src = std::fs::read(f).unwrap_or_else(|e| fail(format!("{}: {e}", f.display())));
        let base = map.add(&f.display().to_string(), &src);
        match parse_file(&src, base, &mut id) {
            Ok(f) => files.push(f),
            Err(e) => report(&map, e),
        }
    }
    dyigo_types::check_package(&files).unwrap_or_else(|e| report(&map, e))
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
    let ir = dyigo_codegen::generate(front_end(o));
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
        .args(["-fuse-ld=lld", "-Wl,-z,now", "-Wl,--gc-sections", "-o"])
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
