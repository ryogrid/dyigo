//! Packages that import "C": `#cgo` lines, the official cgo tool, and how the C files of a
//! package are compiled. Oracle: saveCgo in go/build/build.go; runCgo, CFlags, compilerCmd and
//! getPkgConfigFlags in cmd/go/internal/work/exec.go; checkFlags in security.go there.

use crate::{flags, test, Tags};
use dyigo_regex::Regex;
use dyigo_syntax::ast::File;
use dyigo_syntax::constraint;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where to find cgo, and a directory for its output, created when it is needed.
#[derive(Clone)]
pub struct Cgo {
    pub tool: PathBuf,
    pub work: PathBuf,
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    C,
    Cxx,
    Fortran,
}

/// What there is to compile and link for a package besides its Go files.
#[derive(Default)]
pub struct Build {
    /// Output directory of cgo, for objects as well.
    dir: PathBuf,
    package_dir: PathBuf,
    sources: Vec<(PathBuf, Lang)>,
    /// Arguments of the compilers, as indexed by `Lang`.
    flags: [Vec<String>; 3],
    /// Object files that belong to the package (.syso).
    pub objects: Vec<PathBuf>,
    pub ldflags: Vec<String>,
    /// C names of exported Go functions.
    pub exports: Vec<String>,
}

/// The run of a compiler.
#[derive(Clone)]
pub struct Compile {
    command: Vec<String>,
    dir: PathBuf,
    pub out: PathBuf,
}

impl Compile {
    /// Returns the warnings.
    pub fn run(&self) -> Result<String, String> {
        let out = command(&self.command, &self.dir).output().map_err(|e| format!("cannot run {}: {e}", self.command[0]))?;
        let text = String::from_utf8_lossy(&out.stderr).into_owned();
        if out.status.success() { Ok(text) } else { Err(format!("{} failed:\n{}", self.command[0], text.trim_end())) }
    }
}

fn command(argv: &[String], dir: &Path) -> Command {
    let mut c = Command::new(&argv[0]);
    c.args(&argv[1..]).current_dir(dir).env("LC_ALL", "C").env("PWD", dir);
    c
}

impl Build {
    pub(crate) fn of_objects(objects: Vec<PathBuf>) -> Build {
        Build { objects, ..Build::default() }
    }

    /// Does the linker need the C++ library?
    pub fn cxx(&self) -> bool {
        self.sources.iter().any(|s| s.1 == Lang::Cxx)
    }

    pub fn compile(&self) -> Result<Vec<Compile>, String> {
        let mut v = vec![];
        for (i, (file, lang)) in self.sources.iter().enumerate() {
            let (dir, name) = (file.parent().unwrap(), file.file_name().unwrap());
            let out = self.dir.join(format!("_x{i:03}.o"));
            let mut command = compiler(*lang)?;
            command.extend(["-I".into(), path(&self.package_dir)]);
            command.extend(compiler_flags());
            command.extend_from_slice(&self.flags[*lang as usize]);
            command.extend(["-o".into(), path(&out), "-c".into(), name.to_string_lossy().into()]);
            v.push(Compile { command, dir: dir.into(), out });
        }
        Ok(v)
    }
}

fn path(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The value of an environment variable as a list, or the default if it is empty.
fn env_list(key: &str, default: &str) -> Result<Vec<String>, String> {
    let v = std::env::var(key).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.into());
    let (mut out, mut s) = (vec![], v.trim_start());
    while let Some(c) = s.chars().next() {
        let (word, rest) = if c == '"' || c == '\'' {
            s[1..].split_once(c).ok_or_else(|| format!("could not parse environment variable {key}: unterminated {c} string"))?
        } else {
            s.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((s, ""))
        };
        out.push(word.into());
        s = rest.trim_start();
    }
    Ok(out)
}

fn compiler(lang: Lang) -> Result<Vec<String>, String> {
    match lang {
        Lang::C => env_list("CC", "cc"),
        Lang::Cxx => env_list("CXX", "c++"),
        Lang::Fortran => env_list("FC", "gfortran"),
    }
}
/// The command that links a program.
pub fn linker(cxx: bool) -> Result<Vec<String>, String> {
    compiler(if cxx { Lang::Cxx } else { Lang::C })
}
fn compiler_flags() -> [String; 4] {
    ["-fPIC", "-m64", "-pthread", "-fmessage-length=0"].map(String::from)
}

/// The flags of `#cgo` lines.
#[derive(Default)]
struct Lines {
    c: Vec<String>,
    cpp: Vec<String>,
    cxx: Vec<String>,
    fortran: Vec<String>,
    ld: Vec<String>,
    pkg_config: Vec<String>,
}

/// The doc comments of the imports of "C".
fn preambles(file: &File, src: &[u8]) -> Vec<String> {
    let mut out = vec![];
    for pos in file.imports.iter().zip(&file.import_paths).filter(|(i, _)| i.path == "C").map(|(_, pos)| (*pos - file.pos) as usize) {
        let before = |end: usize, word: &str| {
            let s = src[..end].trim_ascii_end();
            s.ends_with(word.as_bytes()).then(|| s.len() - word.len())
        };
        // The comment belongs to the declaration, or in parentheses to the import.
        let start = before(pos, "import").unwrap_or(pos);
        let mut starts = vec![start];
        starts.extend(before(start, "(").and_then(|p| before(p, "import")));
        for start in starts {
            let group = test::last_comment(&src[..start]);
            let gap = |end: usize| src[end..start].trim_ascii().is_empty() && src[end..start].iter().filter(|b| **b == b'\n').count() <= 1;
            if group.last().is_some_and(|g| gap(g.1)) {
                out.push(test::comment_text(src, &group));
                break;
            }
        }
    }
    out
}

impl Lines {
    /// `saveCgo`.
    fn add(&mut self, name: &str, text: &str, dir: &str, tags: &Tags) -> Result<(), String> {
        for orig in text.split('\n') {
            let line = orig.trim();
            let Some(rest) = line.strip_prefix("#cgo").filter(|r| r.starts_with([' ', '\t'])) else { continue };
            if let [_, "nocallback" | "noescape", _] = line.split_whitespace().collect::<Vec<_>>()[..] {
                continue;
            }
            let invalid = || format!("{name}: invalid #cgo line: {orig}");
            let (head, args) = rest.split_once(':').ok_or_else(invalid)?;
            let mut cond: Vec<&str> = head.split_whitespace().collect();
            let verb = cond.pop().ok_or_else(invalid)?;
            let matches = |c: &&str| {
                let c = if c.contains(['&', '|', '(', ')']) { format!("//go:build {c}") } else { format!("// +build {c}") };
                constraint::parse(&c).is_some_and(|c| tags.eval(&c))
            };
            if !cond.is_empty() && !cond.iter().any(matches) {
                continue;
            }
            let mut args = split_quoted(args).ok_or_else(invalid)?;
            for a in &mut args {
                let safe = !a.is_empty() && a.split("${SRCDIR}").all(|s| s.is_empty() || safe_name(s));
                if !safe || a.contains("${SRCDIR}") && !safe_name(dir) {
                    return Err(format!("{name}: malformed #cgo argument: {a}"));
                }
                *a = a.replace("${SRCDIR}", dir);
            }
            let list = match verb {
                "CFLAGS" => &mut self.c,
                "CPPFLAGS" => &mut self.cpp,
                "CXXFLAGS" => &mut self.cxx,
                "FFLAGS" => &mut self.fortran,
                "LDFLAGS" => &mut self.ld,
                "pkg-config" => &mut self.pkg_config,
                _ => return Err(format!("{name}: invalid #cgo verb: {orig}")),
            };
            if verb != "pkg-config" {
                make_absolute(&mut args, dir);
            }
            list.append(&mut args);
        }
        Ok(())
    }
}

/// `makePathsAbsolute`: for -I and -L, because the compiler runs elsewhere.
fn make_absolute(args: &mut [String], dir: &str) {
    let abs = |p: &str| if p.starts_with('/') { p.to_string() } else { path(&clean(&Path::new(dir).join(p))) };
    let mut next = false;
    for a in args {
        if next {
            *a = abs(a);
            next = false;
        } else if a.starts_with("-I") || a.starts_with("-L") {
            next = a.len() == 2;
            if !next {
                *a = format!("{}{}", &a[..2], abs(&a[2..]));
            }
        }
    }
}
/// path/filepath.Clean of an absolute path.
fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => drop(out.pop()),
            c => out.push(c),
        }
    }
    out
}

/// `safeCgoName`.
fn safe_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| !c.is_ascii() || c.is_ascii_alphanumeric() || "+-.,/=_:$@%! ~^".contains(c))
}

/// Splits at white space outside of quotes. `None` if a quote is not closed.
fn split_quoted(s: &str) -> Option<Vec<String>> {
    let (mut args, mut arg, mut quoted, mut quote) = (vec![], String::new(), false, None);
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match (c, quote) {
            ('\\', _) => arg.push(chars.next()?),
            (_, Some(q)) if c == q => quote = None,
            ('"' | '\'', None) => (quoted, quote) = (true, Some(c)),
            (c, None) if c.is_whitespace() => {
                if quoted || !arg.is_empty() {
                    args.push(std::mem::take(&mut arg));
                }
                quoted = false;
            }
            _ => arg.push(c),
        }
    }
    if quoted || !arg.is_empty() {
        args.push(arg);
    }
    quote.is_none().then_some(args)
}

/// `load.SafeArg`: cannot be taken for a flag.
fn safe_arg(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphanumeric() || "._/".contains(c) || !c.is_ascii())
}

/// A list of patterns that must match completely.
struct Patterns(Vec<Regex>);

impl Patterns {
    fn new(list: &[&str]) -> Patterns {
        Patterns(list.iter().map(|p| Regex::new(&format!("^(?:{p})$")).expect("valid pattern")).collect())
    }
    /// From an environment variable, for exceptions made by the user.
    fn env(name: &str) -> Result<Patterns, String> {
        let Some(v) = std::env::var(name).ok().filter(|v| !v.is_empty()) else { return Ok(Patterns(vec![])) };
        Ok(Patterns(vec![Regex::new(&format!("^(?:{v})$")).map_err(|e| format!("parsing ${name}: {e}"))?]))
    }
    fn contains(&self, s: &str) -> bool {
        self.0.iter().any(|r| r.is_match(s))
    }
}

/// `checkFlags`. A program may come from anywhere, and building it must not run its code: so
/// only harmless flags are permitted. `name` is CFLAGS, for example, and `source` the origin.
fn check_flags(name: &str, source: &str, list: &[String]) -> Result<(), String> {
    if list.is_empty() {
        return Ok(());
    }
    let (good, bad, with_arg): (_, _, &[&str]) = match name {
        "LDFLAGS" => (flags::LINKER, flags::BAD_LINKER, flags::LINKER_WITH_ARG),
        "pkg-config" => (flags::PKG_CONFIG, &[][..], &[]),
        _ => (flags::COMPILER, flags::BAD_COMPILER, flags::COMPILER_WITH_ARG),
    };
    let (good, bad) = (Patterns::new(good), Patterns::new(bad));
    let (mut allow, mut disallow) = (Patterns(vec![]), Patterns(vec![]));
    if name != "pkg-config" {
        allow = Patterns::env(&format!("CGO_{name}_ALLOW"))?;
        disallow = Patterns::env(&format!("CGO_{name}_DISALLOW"))?;
    }
    let mut args = list.iter().peekable();
    while let Some(arg) = args.next() {
        let invalid = |what: &str| Err(format!("invalid flag in {source}: {what} (see https://go.dev/s/invalidflag)"));
        if disallow.contains(arg) {
            return invalid(arg);
        }
        if allow.contains(arg) {
            continue;
        }
        if bad.contains(arg) {
            return invalid(arg);
        }
        if good.contains(arg) {
            continue;
        }
        if arg.starts_with("-Wl,--push-state,") {
            let permitted = |a: &str| good.contains(a) && !bad.contains(a);
            if name == "LDFLAGS" && arg.split(',').skip(1).all(|a| permitted(&format!("-Wl,{a}"))) {
                continue;
            }
            return invalid(arg);
        }
        if !with_arg.contains(&arg.as_str()) {
            return invalid(arg);
        }
        let Some(next) = args.next() else { return invalid(&format!("{arg} without argument")) };
        let combined = format!("{arg}{next}");
        let ok = match arg.as_str() {
            "-l" if name == "LDFLAGS" => {
                let bad = disallow.contains(&combined) || !allow.contains(&combined) && bad.contains(&combined);
                !bad && safe_arg(next) && !next.contains([':', '=', '/', '\\'])
            }
            "-x" => Patterns::new(&[flags::LANGUAGE]).contains(next),
            "-Wl,-R" if safe_arg(next) => true,
            a if a.starts_with("-Wl,") => next.strip_prefix("-Wl,").is_some_and(|n| safe_arg(n) && !n.contains(',')),
            "-I" if next.starts_with(['=', '$']) => {
                next.strip_prefix('=').is_some_and(safe_arg) || next.starts_with("$SYSROOT") && safe_arg(&next[1..])
            }
            _ => safe_arg(next),
        };
        if !ok {
            return invalid(&format!("{arg} {next}"));
        }
    }
    Ok(())
}

/// `buildFlags`: from the environment, unchecked, and from the package.
fn build_flags(name: &str, default: &str, list: &[String]) -> Result<Vec<String>, String> {
    check_flags(name, &format!("#cgo {name}"), list)?;
    let mut v = env_list(&format!("CGO_{name}"), default)?;
    v.extend_from_slice(list);
    Ok(v)
}

/// `getPkgConfigFlags`: the flags for compilers and linker.
fn pkg_config(args: &[String], dir: &Path) -> Result<[Vec<String>; 2], String> {
    let (opts, names): (Vec<String>, Vec<String>) = args.iter().filter(|a| *a != "--").cloned().partition(|a| a.starts_with("--"));
    if args.is_empty() {
        return Ok(Default::default());
    }
    let valid = |n: &str| {
        let file = |f: &str| {
            let f = f.to_lowercase();
            f.ends_with(".pc") || f.split(['<', '>', '=', '!']).any(|p| p.ends_with(".pc"))
        };
        let mut fields = n.split(|c: char| c == ',' || c.is_whitespace()).filter(|f| !f.is_empty()).peekable();
        safe_arg(n) && !n.contains(['/', '\\', ':']) && !n.contains("..") && fields.peek().is_some() && !fields.any(file)
    };
    if let Some(n) = names.iter().find(|n| !valid(n)) {
        return Err(format!("invalid pkg-config package name: {n}"));
    }
    check_flags("pkg-config", "pkg-config", &opts)?;
    let run = |what: &str, name: &str| {
        let mut argv = env_list("PKG_CONFIG", "pkg-config")?;
        argv.push(what.into());
        argv.extend(opts.iter().cloned().chain(["--".into()]).chain(names.iter().cloned()));
        let out = command(&argv, dir).output().map_err(|e| format!("cannot run {}: {e}", argv[0]))?;
        if !out.status.success() {
            return Err(format!("{} failed:\n{}", argv.join(" "), String::from_utf8_lossy(&out.stderr)));
        }
        let v = split_pkg_config(String::from_utf8_lossy(&out.stdout).trim())?;
        check_flags(name, &format!("pkg-config {what}"), &v)?;
        Ok(v)
    };
    Ok([run("--cflags", "CFLAGS")?, run("--libs", "LDFLAGS")?])
}

/// `splitPkgConfigOutput`: by the quoting rules of the shell.
fn split_pkg_config(s: &str) -> Result<Vec<String>, String> {
    let (mut flags, mut flag, mut quoted, mut quote) = (vec![], String::new(), false, None);
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match (c, quote) {
            (_, Some(q)) if c == q => quote = None,
            (_, Some('\'')) => flag.push(c),
            (_, Some(_)) if !"`$\\".contains(c) => flag.push(c),
            ('|' | '&' | ';' | '<' | '>' | '(' | ')' | '$' | '`', _) => return Err(format!("unexpected shell character {c:?} in pkgconf output")),
            ('\\', _) => match chars.next() {
                None if quote.is_some() => break,
                None => return Err("broken character escaping in pkgconf output".into()),
                Some('\n') => {}
                Some(c) => {
                    if quote.is_some() && !"`$\"\\".contains(c) {
                        flag.push('\\');
                    }
                    flag.push(c);
                }
            },
            ('"' | '\'', None) => (quoted, quote) = (true, Some(c)),
            (' ' | '\t' | '\n', None) => {
                if quoted || !flag.is_empty() {
                    flags.push(std::mem::take(&mut flag));
                }
                quoted = false;
            }
            _ => flag.push(c),
        }
    }
    if quote.is_some() {
        return Err("unterminated quoted string in pkgconf output".into());
    }
    if quoted || !flag.is_empty() {
        flags.push(flag);
    }
    Ok(flags)
}

/// A Go file that imports "C".
pub(crate) struct Input<'a> {
    pub path: &'a Path,
    pub file: &'a File,
    pub src: &'a [u8],
}

impl Cgo {
    /// Runs cgo on the files of a package. `others` are its files in other languages. Returns
    /// the generated Go files, to be compiled with the files that do not import "C".
    pub(crate) fn run(&self, import_path: &str, dir: &Path, inputs: &[Input], others: &[PathBuf], tags: &Tags) -> Result<(Vec<PathBuf>, Build), String> {
        let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
        let mut lines = Lines::default();
        for i in inputs {
            for text in preambles(i.file, i.src) {
                lines.add(&path(i.path), &text, &path(&dir), tags)?;
            }
        }
        let [pc_cflags, pc_libs] = pkg_config(&lines.pkg_config, &dir)?;
        const DEFAULT: &str = "-O2 -g";
        let mut cpp = build_flags("CPPFLAGS", "", &lines.cpp)?;
        let c = build_flags("CFLAGS", DEFAULT, &lines.c)?;
        let cxx = build_flags("CXXFLAGS", DEFAULT, &lines.cxx)?;
        let fortran = build_flags("FFLAGS", DEFAULT, &lines.fortran)?;
        let mut ldflags = build_flags("LDFLAGS", DEFAULT, &lines.ld)?;
        cpp.extend(pc_cflags);
        ldflags.extend(pc_libs);

        std::fs::create_dir_all(&self.work).map_err(|e| format!("{}: {e}", self.work.display()))?;
        let n = std::fs::read_dir(&self.work).map_or(0, |d| d.count());
        let obj = self.work.join(format!("b{n:03}"));
        std::fs::create_dir(&obj).map_err(|e| format!("{}: {e}", obj.display()))?;
        cpp.extend(["-I".into(), path(&obj)]);

        // The names of outputs come from those of the inputs without their directories.
        let mut sources = vec![(obj.join("_cgo_export.c"), Lang::C)];
        let mut go_files = vec![obj.join("_cgo_gotypes.go")];
        let mut argv = vec![path(&self.tool), "-objdir".into(), path(&obj), "-importpath".into(), import_path.into()];
        if !ldflags.is_empty() {
            // Read by strings.Fields and strconv.Unquote; flags cannot contain control characters.
            let quoted: Vec<_> = ldflags.iter().map(|f| dyigo_syntax::scanner::quote(f.as_bytes())).collect();
            argv.push(format!("-ldflags={}", quoted.join(" ")));
        }
        argv.push("--".into());
        argv.extend(cpp.iter().chain(&c).cloned());
        for i in inputs {
            let stem = i.path.file_stem().unwrap().to_string_lossy();
            go_files.push(obj.join(format!("{stem}.cgo1.go")));
            sources.push((obj.join(format!("{stem}.cgo2.c")), Lang::C));
            argv.push(path(&std::path::absolute(i.path).map_err(|e| e.to_string())?));
        }
        let mut run = command(&argv, &dir);
        run.env("CC", env_text("CC", "cc")).env("CGO_LDFLAGS", "").env("GOOS", "linux").env("GOARCH", "amd64").env("TERM", "dumb");
        let out = run.output().map_err(|e| {
            format!("cannot run {}: {e}\n(set DYIGO_CGO to the tool cgo of go1.{}, which tools/build-oracle.sh builds)", argv[0], crate::RELEASE)
        })?;
        if !out.status.success() {
            return Err(format!("cgo failed for package {import_path}:\n{}", String::from_utf8_lossy(&out.stderr).trim_end()));
        }
        eprint!("{}", String::from_utf8_lossy(&out.stderr));

        let mut objects = vec![];
        for f in others {
            match f.extension().and_then(|e| e.to_str()).unwrap_or("") {
                "c" => sources.push((f.clone(), Lang::C)),
                "s" | "S" | "sx" => {
                    let text = std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
                    if text.split(|b| *b == b'\n').any(|l| ["TEXT", "DATA", "GLOBL"].iter().any(|w| l.starts_with(w.as_bytes()))) {
                        return Err(format!("package using cgo has Go assembly file {}", f.file_name().unwrap().to_string_lossy()));
                    }
                    sources.push((f.clone(), Lang::C));
                }
                "m" => {
                    sources.push((f.clone(), Lang::C));
                    ldflags.push("-lobjc".into());
                }
                "cc" | "cpp" | "cxx" => sources.push((f.clone(), Lang::Cxx)),
                "f" | "F" | "for" | "f90" => {
                    sources.push((f.clone(), Lang::Fortran));
                    ldflags.push("-lgfortran".into());
                }
                "syso" => objects.push(f.clone()),
                e => return Err(format!("{}: files of type .{e} are not supported", f.display())),
            }
        }
        for (f, _) in &mut sources {
            *f = std::path::absolute(&*f).map_err(|e| e.to_string())?;
        }
        let types = std::fs::read_to_string(&go_files[0]).map_err(|e| e.to_string())?;
        let exports = types.lines().filter_map(|l| l.strip_prefix("//go:cgo_export_dynamic ")?.split_whitespace().last());
        Ok((go_files, Build {
            dir: obj, package_dir: dir, sources, flags: [c, cxx, fortran].map(|f| cpp.iter().cloned().chain(f).collect()), objects, ldflags,
            exports: exports.map(Into::into).collect(),
        }))
    }
}

/// A message about generated code in terms of the source: "C.int" instead of "_Ctype_int".
pub fn readable(msg: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut rest = msg;
    while let Some(i) = rest.find("_C") {
        let (before, name) = rest.split_at(i);
        out += before;
        let kind = name[2..].strip_prefix('2').unwrap_or(&name[2..]);
        let end = ["type_", "func_", "var_", "macro_"].iter().find_map(|k| kind.strip_prefix(k)).filter(|n| n.starts_with(word));
        rest = match end {
            Some(n) if !out.ends_with(word) => {
                out += "C.";
                n
            }
            _ => {
                out += "_C";
                &name[2..]
            }
        };
    }
    out + rest
}

fn env_text(key: &str, default: &str) -> String {
    std::env::var(key).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.into())
}

/// Is it the extension of a file that only packages using cgo may have?
pub(crate) fn foreign(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "c" => "C",
        "cc" | "cpp" | "cxx" => "C++",
        "m" => "Objective-C",
        "f" | "F" | "for" | "f90" => "Fortran",
        "swig" | "swigcxx" => "SWIG",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn cgo_lines() {
        let src = "package p\n\n// #cgo CFLAGS: -x\n\n/*\n#cgo linux,amd64 CFLAGS: -DA=1 -Ia '-DB=b c'\n#cgo windows CFLAGS: -DC\n\
                   #cgo noescape f\n #cgo LDFLAGS: -L${SRCDIR}/x -lm\n*/\nimport \"C\"\nimport (\n\t\"fmt\"\n\t// #cgo CFLAGS: -DD\n\t\"C\"\n)\n";
        let (file, errors) = dyigo_syntax::parse(src.as_bytes(), 1, &mut 0);
        assert!(errors.is_empty());
        let mut l = Lines::default();
        for t in preambles(&file, src.as_bytes()) {
            l.add("x.go", &t, "/d", &Tags::default()).unwrap();
        }
        assert_eq!(l.c, strings(&["-DA=1", "-I/d/a", "-DB=b c", "-DD"]));
        assert_eq!(l.ld, strings(&["-L/d/x", "-lm"]));
        let mut add = |s: &str| l.add("x.go", s, "/d", &Tags::default());
        assert_eq!(add("#cgo CFLAGS -x"), Err("x.go: invalid #cgo line: #cgo CFLAGS -x".into()));
        assert_eq!(add("#cgo X: -x"), Err("x.go: invalid #cgo verb: #cgo X: -x".into()));
        assert_eq!(add("#cgo CFLAGS: -D`x`"), Err("x.go: malformed #cgo argument: -D`x`".into()));
    }

    #[test]
    fn safe_flags() {
        // From cmd/go/internal/work/security_test.go.
        for f in ["-DFOO=BAR", "-Wall", "-std=c99", "-I/x", "-O3", "-g", "-D X", "-I =/usr/include", "-x c++", "-framework Foo"] {
            assert_eq!(check_flags("CFLAGS", "test", &strings(&f.split(' ').collect::<Vec<_>>())), Ok(()), "{f}");
        }
        for f in ["-D@X", "-Wa,-foo", "-I@foo", "-fplugin=x", "-x @c", "-D", "-D -foo", "-B/x", "-o x", "-gen-cdb-fragment-path=x"] {
            assert!(check_flags("CFLAGS", "test", &strings(&f.split(' ').collect::<Vec<_>>())).is_err(), "{f}");
        }
        for f in ["-lm", "-l m", "-L/x", "-Wl,-rpath,x", "-Wl,-rpath -Wl,x", "-Wl,-R /foo", "libx.so", "-Wl,--push-state,--as-needed", "-static"] {
            assert_eq!(check_flags("LDFLAGS", "test", &strings(&f.split(' ').collect::<Vec<_>>())), Ok(()), "{f}");
        }
        for f in ["-Wl,-D@X", "-l@foo", "-l -foo", "-Wl,--as-needed,@foo", "-Wl,--push-state,@foo", "-T x", "@x", "-Wl,-rpath,@x", "-library x"] {
            assert!(check_flags("LDFLAGS", "test", &strings(&f.split(' ').collect::<Vec<_>>())).is_err(), "{f}");
        }
    }

    #[test]
    fn messages() {
        assert_eq!(readable("x (_Ctype_int) _C2func_f *_Cvar_x a_Ctype_b _Cfunc_ _Cx"), "x (C.int) C.f *C.x a_Ctype_b _Cfunc_ _Cx");
    }

    #[test]
    fn pkg_config_output() {
        assert_eq!(split_pkg_config(r#"-I/a\ b "-DX=\"1\"" '-Y z'"#), Ok(strings(&["-I/a b", "-DX=\"1\"", "-Y z"])));
        assert!(split_pkg_config("a;b").is_err() && split_pkg_config("\"a").is_err() && split_pkg_config("a\\").is_err());
    }
}
