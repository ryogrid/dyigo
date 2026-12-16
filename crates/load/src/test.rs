//! Test programs: a package with its tests and the main package that runs them.
//! Oracle: cmd/go/internal/load/test.go, go/doc/example.go.

use super::*;
use dyigo_syntax::ast::{Decl, Expr, ExprKind, FuncDecl};
use dyigo_syntax::scanner::{quote, Comments, Event, Scanner, Tok};
use std::fmt::Write;

/// What `parse_package` finds in the test files of a package.
#[derive(Default)]
pub(super) struct Tests {
    funcs: Funcs,
    /// Is there any test file?
    found: bool,
    /// The package p_test.
    external: Option<Package>,
}

/// testFuncs of the oracle: the entries of the tables in the main package.
#[derive(Default)]
struct Funcs {
    tests: String,
    benchmarks: String,
    fuzz_targets: String,
    examples: String,
    /// The call of TestMain.
    main: Option<String>,
    /// Are functions of the package and of its external tests referred to?
    need: [bool; 2],
}

impl Loader {
    /// Loads the program that tests the package `path`; its main package comes last. `None`
    /// if there are no test files. Every import of the package, also in those that its tests
    /// depend on, denotes the variant with the package's own test files.
    pub fn load_test(&mut self, path: &str) -> Result<Option<Program>, String> {
        let found = self.find(path, None)?;
        let (mut st, mut tests) = (State::default(), Tests::default());
        self.set_strings.push(("testing".into(), "testBinary".into(), "1".into()));
        let p = self.parse_package(found, &mut st.program, Some(&mut tests))?;
        if !tests.found {
            return Ok(None);
        }
        let mut main = Package {
            path: format!("{}.test", p.path), dir: p.dir.clone(), name: "main".into(), files: vec![], file_names: vec![], asm_files: vec![], cgo: None,
            go_version: format!("go1.{}", tags::RELEASE), in_std: p.in_std, std_asm: false, imports: BTreeMap::new(),
        };
        let import_path = if p.path == "command-line-arguments" { "" } else { &p.path };
        let module = self.module.as_ref().filter(|_| !p.in_std).map_or("", |m| &m.path);
        let src = tests.funcs.main_package(&p.path, [!p.files.is_empty(), tests.external.is_some()], import_path, module);
        let file = self.parse(Path::new("_testmain.go"), src.as_bytes(), &mut st.program);
        self.add_file(&mut main, "_testmain.go".into(), file);

        st.test_main = main.path.clone();
        let own = tests.external.into_iter().chain(Some(p).filter(|p| !p.files.is_empty()));
        st.parsed = own.map(|p| (p.path.clone(), p)).collect();
        self.visit_parsed(main, &mut st);
        Ok(Some(st.program))
    }

    /// Takes over the test files (`parts` of the package itself, of p_test).
    pub(super) fn add_tests(&mut self, p: &mut Package, parts: [Vec<(PathBuf, File, Vec<u8>)>; 2], tests: &mut Tests) -> Result<(), String> {
        tests.found = parts.iter().any(|v| !v.is_empty());
        for (i, files) in parts.into_iter().enumerate() {
            for (path, file, src) in files {
                tests.funcs.add(&file, &src, i, &self.source_map.borrow())?;
                if i == 0 {
                    self.add_file(p, path, file);
                    continue;
                }
                let x = tests.external.get_or_insert_with(|| Package {
                    path: format!("{}_test", p.path), dir: p.dir.clone(), name: String::new(), files: vec![], file_names: vec![],
                    asm_files: vec![], cgo: None, go_version: p.go_version.clone(), in_std: p.in_std, std_asm: false, imports: BTreeMap::new(),
                });
                self.add_file(x, path, file);
            }
        }
        Ok(())
    }
}

/// Does the function have just one parameter, of type *x.`arg` or *`arg`, and no result? What
/// testing is imported as is not known here.
fn is_test_func(f: &FuncDecl, arg: &str) -> bool {
    let [p] = &f.sig.params[..] else { return false };
    let ExprKind::Star(x) = &p.ty.kind else { return false };
    let named = match &x.kind {
        ExprKind::Ident(n) => n == arg,
        ExprKind::Selector(_, n) => n.name == arg,
        _ => false,
    };
    named && f.sig.results.is_empty() && !f.sig.variadic
}

/// Is it `prefix`, followed by anything but a lower case letter?
fn is_test(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix).is_some_and(|r| !r.starts_with(char::is_lowercase))
}

impl Funcs {
    fn add(&mut self, file: &File, src: &[u8], external: usize, map: &SourceMap) -> Result<(), String> {
        let pkg = ["_test", "_xtest"][external];
        for d in &file.decls {
            let Decl::Func(f) = d else { continue };
            let name = f.name.name.as_str();
            if f.recv.is_some() {
                continue;
            }
            let check = |arg: &str| {
                let why = if !f.tparams.is_empty() {
                    "test functions cannot have type parameters".into()
                } else if !is_test_func(f, arg) {
                    format!("must be: func {name}({} *testing.{arg})", arg.to_lowercase())
                } else {
                    return Ok(());
                };
                Err(format!("{}: wrong signature for {name}, {why}", map.position(f.pos)))
            };
            let entry = format!("\t{{\"{name}\", {pkg}.{name}}},\n");
            if name == "TestMain" && !is_test_func(f, "T") {
                check("M")?;
                if self.main.replace(format!("{pkg}.{name}")).is_some() {
                    return Err("multiple definitions of TestMain".into());
                }
            } else if is_test(name, "Test") {
                check("T")?;
                self.tests += &entry;
            } else if is_test(name, "Benchmark") {
                check("B")?;
                self.benchmarks += &entry;
            } else if is_test(name, "Fuzz") {
                check("F")?;
                self.fuzz_targets += &entry;
            } else if let (true, [], [], Some(body)) = (is_test(name, "Example"), &f.sig.params[..], &f.sig.results[..], &f.body) {
                let body = &src[(body.pos - file.pos) as usize..=(body.end - file.pos) as usize];
                // Examples without expected output are only compiled.
                let Some((output, unordered)) = example_output(body) else { continue };
                let _ = writeln!(self.examples, "\t{{\"{name}\", {pkg}.{name}, {}, {unordered}}},", quote(output.as_bytes()));
            } else {
                continue;
            }
            self.need[external] = true;
        }
        Ok(())
    }

    /// `have`: is there a package `path` (possibly only of test files), and p_test?
    fn main_package(&self, path: &str, have: [bool; 2], import_path: &str, module: &str) -> String {
        let mut imports = String::new();
        for (i, (name, suffix)) in [("_test", ""), ("_xtest", "_test")].into_iter().enumerate() {
            if have[i] {
                let _ = writeln!(imports, "\t{} {}", if self.need[i] { name } else { "_" }, quote(format!("{path}{suffix}").as_bytes()));
            }
        }
        let (reflect, run) = match &self.main {
            Some(f) => ("\t\"reflect\"\n", format!("\t{f}(m)\n\tos.Exit(int(reflect.ValueOf(m).Elem().FieldByName(\"exitCode\").Int()))\n")),
            None => ("", "\tos.Exit(m.Run())\n".into()),
        };
        let Funcs { tests, benchmarks, fuzz_targets, examples, .. } = self;
        let (module, import_path) = (quote(module.as_bytes()), quote(import_path.as_bytes()));
        format!(
            "// Code generated by 'dyigo test'. DO NOT EDIT.

package main

import (
\t\"os\"
{reflect}\t\"testing\"
\t\"testing/internal/testdeps\"
{imports})

var tests = []testing.InternalTest{{
{tests}}}

var benchmarks = []testing.InternalBenchmark{{
{benchmarks}}}

var fuzzTargets = []testing.InternalFuzzTarget{{
{fuzz_targets}}}

var examples = []testing.InternalExample{{
{examples}}}

func init() {{
\ttestdeps.ModulePath = {module}
\ttestdeps.ImportPath = {import_path}
}}

func main() {{
\tm := testing.MainStart(testdeps.TestDeps{{}}, tests, benchmarks, fuzzTargets, examples)
{run}}}
"
        )
    }
}

/// The expected output in the last comment of a function body (with its braces), and whether
/// the order of its lines is irrelevant.
fn example_output(body: &[u8]) -> Option<(String, bool)> {
    let text = comment_text(body, &last_comment(body));
    let mut rest = text.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let mut skip = |word: &str| {
        let found = rest.get(..word.len()).is_some_and(|s| s.eq_ignore_ascii_case(word));
        if found {
            rest = &rest[word.len()..];
        }
        found
    };
    let unordered = skip("unordered ");
    if !skip("output:") {
        return None;
    }
    let rest = rest.trim_start_matches(' ');
    Some((rest.strip_prefix('\n').unwrap_or(rest).into(), unordered))
}

/// The comments of the last comment group, as grouped by go/parser: without tokens or empty
/// lines between them, and without those that share a line with a token before the group.
pub(super) fn last_comment(src: &[u8]) -> Vec<(usize, usize)> {
    let line_starts: Vec<usize> = std::iter::once(0).chain(src.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i + 1)).collect();
    let line = |off: usize| line_starts.partition_point(|s| *s <= off);
    let (mut tokens, mut comments) = (vec![], vec![]);
    let mut s = Scanner::new(src, 0, Comments::All);
    loop {
        s.next();
        for e in s.events.drain(..) {
            if let Event::Comment { start, len, .. } = e {
                comments.push((start, start + len));
            }
        }
        match s.tok {
            Tok::Eof => break,
            // Those inserted at the end of a line are not in the text.
            Tok::Semi if s.semi() != "semicolon" => {}
            _ => tokens.push(s.start),
        }
    }
    let mut group: Vec<(usize, usize)> = vec![];
    let mut trailing = false;
    for (start, end) in comments {
        let token = tokens.partition_point(|t| *t < start).checked_sub(1).map(|i| tokens[i]);
        let joined = group.last().is_some_and(|&(prev, prev_end)| {
            token.is_none_or(|t| t < prev) && line(start) <= line(prev_end - 1) + usize::from(!trailing)
        });
        if !joined {
            group.clear();
            trailing = token.is_some_and(|t| line(t) == line(start));
        }
        group.push((start, end));
    }
    group
}

/// ast.CommentGroup.Text.
pub(super) fn comment_text(src: &[u8], group: &[(usize, usize)]) -> String {
    let group: Vec<_> = group.iter().map(|(a, b)| String::from_utf8_lossy(&src[*a..*b]).replace('\r', "")).collect();
    let mut lines: Vec<&str> = vec![];
    for c in &group {
        let text = match c.strip_prefix("//") {
            Some(t) => match t.strip_prefix(' ') {
                Some(t) => t,
                None if is_directive(t) => continue,
                None => t,
            },
            None => &c[2..c.len() - 2],
        };
        for l in text.split('\n').map(|l| l.trim_end_matches([' ', '\t', '\r'])) {
            if !l.is_empty() || lines.last().is_some_and(|l| !l.is_empty()) {
                lines.push(l);
            }
        }
    }
    if lines.last().is_some_and(|l| !l.is_empty()) {
        lines.push("");
    }
    lines.join("\n")
}

/// Is the comment a directive such as "line x" or "go:noinline" (go/ast)?
fn is_directive(c: &str) -> bool {
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    ["line ", "extern ", "export "].iter().any(|p| c.starts_with(p))
        || c.split_once(':').is_some_and(|(a, b)| word(a) && b.get(..1).is_some_and(word))
}

/// Replaces the value of a package variable, like the flag -X of the oracle's linker, or
/// of a constant.
pub(super) fn set_string(file: &mut File, name: &str, value: &[u8], id: &mut ExprId) {
    for d in &mut file.decls {
        if let Decl::Var(v) | Decl::Const(v) = d {
            if v.names.len() == 1 && v.names[0].name == name {
                let pos = v.values.first().map_or(v.names[0].pos, |x| x.pos);
                v.values = vec![Expr { id: *id, pos, op: pos, end: pos, kind: ExprKind::Str(value.into()) }];
                *id += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_outputs() {
        let out = |s: &str| example_output(format!("{{\n{s}\n}}").as_bytes());
        let some = |s: &str, u| Some((s.to_string(), u));
        assert_eq!(out("f()\n// Output: a\n//  b  \n//\n//\n// c"), some("a\n b\n\nc\n", false));
        assert_eq!(out("f()\n// Unordered output:\n// a"), some("a\n", true));
        assert_eq!(out("f()\n// OUTPUT:"), some("", false));
        assert_eq!(out("f()\n/* Output:\nx\n*/"), some("x\n", false));
        assert_eq!(out("// Output: a\nf()"), some("a\n", false));
        assert_eq!(out("// Output: a\n\n// b"), None);
        assert_eq!(out("f() // Output:\n// a"), None);
        assert_eq!(out("f() // Output: a"), some("a\n", false));
        assert_eq!(out("f()\n// Output:\n//go:x\n// a"), some("a\n", false));
        assert_eq!(out("f()"), None);
        assert_eq!(out("s := \"// Output: a\""), None);
    }

    #[test]
    fn names() {
        assert!(is_test("Test", "Test") && is_test("TestX", "Test") && is_test("Test_x", "Test") && is_test("Test1", "Test"));
        assert!(!is_test("Testing", "Test") && !is_test("Tes", "Test"));
    }
}
