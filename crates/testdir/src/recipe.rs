//! Execution recipes, e.g. `// errorcheck -0 -lang=go1.17`, and the meaning of
//! their flags.

use dyigo_load::Tags;
use dyigo_syntax::constraint;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Pass,
    Fail,
    /// The compiler or this runner says that it lacks something.
    Unsupported,
    /// Excluded by the test itself.
    Skip,
    /// Not meaningful for a compiler other than gc.
    NA,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub action: String,
    pub want_error: bool,
    pub want_auto: bool,
    /// Every file of a directory is a package of its own.
    pub single_file_pkgs: bool,
    pub timeout: Option<u64>,
    pub go_mod_version: String,
    /// For the environment of the program.
    pub godebug: Vec<String>,
    /// For dyigo.
    pub flags: Vec<String>,
    /// More source files, as `go run` takes them from its arguments.
    pub files: Vec<String>,
    /// For the program.
    pub args: Vec<String>,
}

enum Use {
    Pass,
    /// The flag has no influence on the result that is compared.
    Ignore,
    NA(&'static str),
}

const NO_GC_DEBUG: &str = "prints or changes decisions of gc's optimizer";
const NO_RUNTIME_MODE: &str = "gc flag for compiling the runtime";

/// What becomes of a compiler flag; the first entry that matches decides. An entry
/// ending in `*` matches all flags that start with it.
const FLAGS: &[(&str, Use)] = &[
    ("-lang=*", Use::Pass),
    // Functions without body are errors.
    ("-complete", Use::Pass),
    // Optimization and strictness that may differ without changing the meaning.
    ("-N", Use::Ignore),
    ("-l", Use::Ignore),
    ("-l=*", Use::Ignore),
    ("-e", Use::Ignore),
    ("-c=*", Use::Ignore),
    ("-p=p", Use::Ignore),
    ("-p=main", Use::Ignore),
    // Internal consistency checks of gc and its linker.
    ("-d=panic", Use::Ignore),
    ("-d=ssa/check/on", Use::Ignore),
    ("-d=ssa/check/seed*", Use::Ignore),
    ("-strictdups=*", Use::Ignore),
    ("-w=0", Use::Ignore),
    ("-e=0", Use::NA("limits the number of errors that gc prints")),
    ("-m*", Use::NA("prints escape analysis and inlining decisions of gc")),
    ("-live*", Use::NA("prints liveness analysis of gc")),
    ("-wb*", Use::NA("write barriers of gc")),
    ("-d=checkptr*", Use::NA("instrumentation for unsafe pointers by gc")),
    ("-d=libfuzzer", Use::NA("instrumentation for fuzzing by gc")),
    ("-d=*", Use::NA(NO_GC_DEBUG)),
    ("-race", Use::NA("instrumentation for the race detector by gc")),
    ("-std", Use::NA(NO_RUNTIME_MODE)),
    ("-+", Use::NA(NO_RUNTIME_MODE)),
    ("-p=*", Use::NA(NO_RUNTIME_MODE)),
    ("-B", Use::NA("disables bounds checks")),
    ("-smallframes", Use::NA("stack frame limit of gc")),
    ("-dynlink", Use::NA("shared libraries of gc")),
    ("-spectre=*", Use::NA("code generation mode of gc")),
    ("-clobberdead*", Use::NA("code generation mode of gc")),
    ("-k=*", Use::NA("field tracking experiment of gc")),
    ("-goexperiment", Use::NA("needs an experiment of gc")),
];

fn flag_use(flag: &str) -> Option<&'static Use> {
    let matches = |p: &str| p.strip_suffix('*').map_or(p == flag, |p| flag.starts_with(p));
    FLAGS.iter().find(|(p, _)| matches(p)).map(|(_, u)| u)
}

/// The comment with the recipe: the first line that is neither empty nor a build constraint.
fn recipe_line(src: &str) -> &str {
    let lines = src.lines().filter(|l| !constraint::is_go_build(l) && !constraint::is_plus_build(l));
    lines.map(|l| l.strip_prefix("//").unwrap_or(l).trim()).find(|l| !l.is_empty()).unwrap_or("")
}
/// Only the kind of the recipe.
pub fn action(src: &str) -> String {
    let a = recipe_line(src).split_whitespace().next().unwrap_or("");
    if a.starts_with(|c: char| c.is_ascii_lowercase()) { a.into() } else { "none".into() }
}

/// Build tags as the oracle's runner sees them.
pub fn tag_matches(name: &str) -> bool {
    matches!(name, "cgo" | "test_run") || (name != "unix" && Tags::default().contains(name))
}

impl Recipe {
    /// Reads the recipe of a test. `Err` if the test is not to be run.
    pub fn parse(src: &str) -> Result<Recipe, (Verdict, String)> {
        let fail = |m: &str| (Verdict::Fail, m.to_string());
        let mut words = split_quoted(recipe_line(src)).ok_or(fail("invalid test recipe"))?.into_iter().peekable();
        let mut r = Recipe {
            action: words.next().ok_or(fail("execution recipe not found"))?, want_error: false, want_auto: false,
            single_file_pkgs: false, timeout: None, go_mod_version: "1.14".into(), godebug: vec![], flags: vec![], files: vec![], args: vec![],
        };
        // Constraints count only up to the code.
        let header = src.split("\npackage").next().unwrap_or("");
        if let Some(l) = header.lines().take_while(|l| !l.starts_with("package ")).find(|l| constraint::parse(l).is_some_and(|c| !c.eval(&tag_matches))) {
            return Err((Verdict::Skip, l.into()));
        }
        match &r.action[..] {
            "compile" | "compiledir" | "build" | "builddir" | "buildrundir" | "run" | "buildrun" | "runoutput" | "rundir" | "runindir"
            | "errorcheckandrundir" => {}
            "errorcheck" | "errorcheckdir" | "errorcheckoutput" => r.want_error = true,
            "errorcheckwithauto" => {
                r.want_error = true;
                r.want_auto = true;
            }
            "asmcheck" => return Err((Verdict::NA, "compares the assembly that gc generates".into())),
            "skip" => return Err((Verdict::Skip, "skip".into())),
            a => return Err((Verdict::Fail, format!("unknown pattern {a:?}"))),
        }
        while let Some(f) = words.next_if(|w| w.starts_with('-')) {
            let mut value = || words.next().ok_or((Verdict::Fail, format!("{f} needs an argument")));
            match &f[..] {
                "-1" => r.want_error = true,
                "-0" => r.want_error = false,
                "-s" => r.single_file_pkgs = true,
                "-t" => r.timeout = Some(value()?.parse().map_err(|_| fail("-t needs a number"))?),
                "-godebug" => r.godebug.push(value()?),
                "-gomodversion" => r.go_mod_version = value()?,
                // Flags for the compiler within flags for the go command.
                "-gcflags" | "--gcflags" => {
                    let v = value()?;
                    r.add_flags(&v)?;
                }
                // In recipes of directories all the rest are linker flags.
                "-ldflags" => {}
                _ => match f.trim_start_matches('-').split_once('=') {
                    Some(("gcflags", v)) => r.add_flags(v)?,
                    _ => r.add_flag(&f)?,
                },
            }
        }
        while let Some(f) = words.next_if(|w| w.ends_with(".go")) {
            r.files.push(f);
        }
        r.args = words.collect();
        Ok(r)
    }

    fn add_flags(&mut self, v: &str) -> Result<(), (Verdict, String)> {
        v.strip_prefix("all=").unwrap_or(v).split_whitespace().try_for_each(|f| self.add_flag(f))
    }
    fn add_flag(&mut self, f: &str) -> Result<(), (Verdict, String)> {
        // Several debug options can share one flag.
        if let Some(list) = f.strip_prefix("-d=").filter(|l| l.contains(',')) {
            return list.split(',').try_for_each(|d| self.add_flag(&format!("-d={d}")));
        }
        match flag_use(f) {
            Some(Use::Pass) => self.flags.push(f.into()),
            Some(Use::Ignore) => {}
            Some(Use::NA(why)) => return Err((Verdict::NA, format!("{f}: {why}"))),
            None => return Err((Verdict::Unsupported, format!("flag {f}"))),
        }
        Ok(())
    }
}

/// Splits at white space outside quotes. `None` if quotes are unbalanced.
fn split_quoted(s: &str) -> Option<Vec<String>> {
    let (mut out, mut arg) = (vec![], None::<String>);
    let mut quote = None;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => arg.get_or_insert_default().push(chars.next()?),
            c if quote == Some(c) => quote = None,
            c if quote.is_some() => arg.get_or_insert_default().push(c),
            '"' | '\'' => {
                quote = Some(c);
                arg.get_or_insert_default();
            }
            c if c.is_whitespace() => out.extend(arg.take()),
            c => arg.get_or_insert_default().push(c),
        }
    }
    out.extend(arg);
    quote.is_none().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes() {
        let p = |s: &str| Recipe::parse(&format!("{s}\n\npackage main\n"));
        let r = p("// errorcheck -0 -lang=go1.17 -l").unwrap();
        assert_eq!((&r.action[..], r.want_error, &r.flags[..]), ("errorcheck", false, &["-lang=go1.17".to_string()][..]));
        let r = p("//go:build linux\n\n// run -gcflags='all=-N -l' a \"b c\"").unwrap();
        assert_eq!((&r.action[..], r.flags.len(), &r.args[..]), ("run", 0, &["a".to_string(), "b c".to_string()][..]));
        let r = p("// rundir -ldflags -strictdups=2 -w=0").unwrap();
        assert!(r.flags.is_empty() && r.args.is_empty());
        assert_eq!(p("// buildrun -t 45").unwrap().timeout, Some(45));
        let r = p("// runoutput ./a.go x").unwrap();
        assert_eq!((&r.files[..], &r.args[..]), (&["./a.go".to_string()][..], &["x".to_string()][..]));
        let v = |s: &str| p(s).unwrap_err().0;
        assert_eq!(v("// errorcheck -0 -m -l"), Verdict::NA);
        assert_eq!(v("// errorcheck -0 -d=ssa/check/on,escapealias=1"), Verdict::NA);
        assert_eq!(v("// run -goexperiment fieldtrack"), Verdict::NA);
        assert_eq!(v("// asmcheck"), Verdict::NA);
        assert_eq!(v("// run -tags=purego"), Verdict::Unsupported);
        assert_eq!(v("//go:build !linux\n// run"), Verdict::Skip);
        assert_eq!(v("// skip"), Verdict::Skip);
        assert_eq!(v("// nonsense"), Verdict::Fail);
    }

    #[test]
    fn tags() {
        assert!(tag_matches("linux") && tag_matches("cgo") && tag_matches("go1.27") && !tag_matches("go1.28") && !tag_matches("unix"));
    }
}
