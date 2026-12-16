//! Finds and parses the packages of a program, with everything they import.
//! Oracle: go/build/build.go and cmd/go/internal/load, as far as needed to compile
//! programs whose modules are on this computer, see modules.rs.
//! Packages that import "C" are processed by cgo first, see cgo.rs.

pub mod cgo;
mod flags;
mod modules;
mod overlay;
mod patterns;
pub mod tags;
mod test;

use dyigo_syntax::ast::{ExprId, File};
use dyigo_syntax::{parse, Error, Pos, SourceMap};
use std::cell::RefCell;
use dyigo_syntax::hash::HashMap;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
pub use tags::{Tags, RELEASE};

/// A module that provides packages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub path: String,
    pub dir: PathBuf,
    /// E.g. "go1.21"; "go1.16" if the file has no go line.
    pub go_version: String,
}

/// Where the files of a package are.
#[derive(Clone, Debug)]
pub enum Source {
    /// The files that build tags permit, without tests.
    Dir(PathBuf),
    /// Exactly these files.
    Files(Vec<PathBuf>),
}

pub struct Package {
    /// "command-line-arguments" for a file list, "vendor/golang.org/x/..." for
    /// packages vendored by the standard library.
    pub path: String,
    pub dir: PathBuf,
    pub name: String,
    pub files: Vec<&'static File>,
    pub file_names: Vec<PathBuf>,
    /// Assembly files permitted by build tags (directories only).
    pub asm_files: Vec<PathBuf>,
    /// If the package imports "C".
    pub cgo: Option<cgo::Build>,
    /// E.g. "go1.27"; empty permits everything. Files may have their own version.
    pub go_version: String,
    pub in_std: bool,
    /// Of the standard library, but with its assembly (the rule "asm" of overlay/MANIFEST).
    pub std_asm: bool,
    /// Import paths as written, and the paths of the packages they denote. Without
    /// "unsafe" and imports that failed.
    pub imports: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct Program {
    /// Every package comes after those it imports.
    pub packages: Vec<Package>,
    pub syntax_errors: Vec<Error>,
    /// Packages that cannot be found or loaded, and import cycles; at the position of the
    /// import path, or 0 for the packages asked for.
    pub import_errors: Vec<Error>,
}

impl Program {
    pub fn package(&self, path: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.path == path)
    }
}

pub struct Loader {
    goroot: PathBuf,
    pub tags: Tags,
    /// For packages that import "C". Those of the standard library do so only if a rule of the
    /// overlay says it; all others have the tag "cgo".
    pub cgo: Option<cgo::Cgo>,
    /// See `overlay.rs`.
    overlay: Option<PathBuf>,
    rules: overlay::Rules,
    pub module: Option<Module>,
    /// The modules it requires.
    dependencies: Vec<Module>,
    /// Version of packages that belong neither to a module nor to the standard library.
    pub go_version: String,
    /// Packages at given import paths, which take precedence over all others.
    pub extra: HashMap<String, Source>,
    /// What `./x` is relative to when imported by files outside a module, like the
    /// flag -D of the oracle's compiler: with "test" it denotes test/x.
    pub local_prefix: Option<String>,
    /// Packages, variables and the values they get, like the flag -X of the oracle's linker.
    pub set_strings: Vec<(String, String, String)>,
    /// For `Checker::new`.
    pub source_map: Rc<RefCell<SourceMap>>,
    pub next_id: ExprId,
}

/// A package found but not yet parsed.
struct Found {
    path: String,
    source: Source,
    go_version: String,
    in_std: bool,
}

#[derive(Default)]
struct State {
    program: Program,
    /// Packages that are loaded (true) or being loaded, by path.
    done: HashMap<String, bool>,
    /// The chain of imports being followed.
    stack: Vec<String>,
    /// Packages that are parsed but not yet loaded: those under test.
    parsed: HashMap<String, Package>,
    /// Path of the main package of a test program, which imports the packages in `parsed`
    /// by their paths; otherwise empty.
    test_main: String,
}

impl Loader {
    pub fn new(goroot: PathBuf) -> Loader {
        Loader {
            goroot, tags: Tags::default(), cgo: None, overlay: None, rules: Default::default(), module: None, dependencies: vec![], go_version: String::new(), extra: HashMap::default(),
            local_prefix: None, set_strings: vec![], source_map: Rc::default(), next_id: 0,
        }
    }

    /// Uses the overlay in `dir`, whose file MANIFEST holds rules for packages.
    pub fn set_overlay(&mut self, dir: &Path) -> Result<(), String> {
        self.rules = overlay::Rules::read(&dir.join("MANIFEST"))?;
        self.overlay = Some(dir.into());
        Ok(())
    }

    /// Makes the module in `dir` the main module.
    pub fn set_module(&mut self, dir: &Path) -> Result<(), String> {
        let file = dir.join("go.mod");
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let m = modules::GoMod::parse(&text);
        self.dependencies = modules::dependencies(&m, dir);
        let go_version = m.go_version();
        let path = m.path.ok_or_else(|| format!("{}: no module declaration", file.display()))?;
        self.module = Some(Module { path, dir: dir.into(), go_version });
        Ok(())
    }

    /// Loads the files as one package.
    pub fn load_files(&mut self, files: &[PathBuf]) -> Program {
        let found = Found {
            path: "command-line-arguments".into(), source: Source::Files(files.to_vec()),
            go_version: self.module.as_ref().map_or(&self.go_version, |m| &m.go_version).clone(), in_std: false,
        };
        self.load(vec![found], vec![])
    }

    /// Loads the package in a directory, of the main module if it is inside of it.
    pub fn load_dir(&mut self, dir: &Path) -> Program {
        let module = self.module.as_ref().and_then(|m| Some((m, dir.strip_prefix(&m.dir).ok()?.to_str()?)));
        let (path, go_version) = match module {
            Some((m, "")) => (m.path.clone(), &m.go_version),
            Some((m, sub)) => (format!("{}/{sub}", m.path), &m.go_version),
            None => ("command-line-arguments".into(), &self.go_version),
        };
        let found = Found { path, source: Source::Dir(dir.into()), go_version: go_version.clone(), in_std: false };
        self.load(vec![found], vec![])
    }

    /// Loads packages by import path.
    pub fn load_paths(&mut self, paths: &[&str]) -> Program {
        let (mut found, mut errors) = (vec![], vec![]);
        for p in paths {
            match self.find(p, None) {
                Ok(f) => found.push(f),
                Err(msg) => errors.push(Error { pos: 0, msg }),
            }
        }
        self.load(found, errors)
    }

    fn load(&mut self, roots: Vec<Found>, import_errors: Vec<Error>) -> Program {
        let mut st = State::default();
        st.program.import_errors = import_errors;
        for f in roots {
            if !st.done.contains_key(&f.path) {
                if let Err(msg) = self.visit(f, &mut st) {
                    st.program.import_errors.push(Error { pos: 0, msg });
                }
            }
        }
        st.program
    }

    /// Loads a package after its imports.
    fn visit(&mut self, f: Found, st: &mut State) -> Result<(), String> {
        let p = match st.parsed.remove(&f.path) {
            Some(p) => p,
            None => self.parse_package(f, &mut st.program, None)?,
        };
        self.visit_parsed(p, st);
        Ok(())
    }

    fn visit_parsed(&mut self, mut p: Package, st: &mut State) {
        st.done.insert(p.path.clone(), false);
        st.stack.push(p.path.clone());
        // In the order of their paths, as go list does.
        let mut imports: BTreeMap<&str, Pos> = BTreeMap::new();
        for f in &p.files {
            for (i, pos) in f.imports.iter().zip(&f.import_paths) {
                imports.entry(&i.path).or_insert(*pos);
            }
        }
        for (path, pos) in imports {
            if path == "unsafe" {
                continue;
            }
            match self.import(path, &p, st) {
                Ok(resolved) => drop(p.imports.insert(path.into(), resolved)),
                Err(msg) => st.program.import_errors.push(Error { pos, msg }),
            }
        }
        st.stack.pop();
        st.done.insert(p.path.clone(), true);
        st.program.packages.push(p);
    }

    fn import(&mut self, path: &str, from: &Package, st: &mut State) -> Result<String, String> {
        if from.path == st.test_main {
            if let Some(p) = st.parsed.remove(path) {
                self.visit_parsed(p, st);
            }
            if st.done.contains_key(path) {
                return Ok(path.into());
            }
        }
        let f = self.find(path, Some(from))?;
        let resolved = f.path.clone();
        match st.done.get(&resolved) {
            Some(true) => {}
            Some(false) => {
                let start = st.stack.iter().position(|p| *p == resolved).unwrap_or(0);
                let chain = st.stack[start..].join(" imports ");
                let test = if st.test_main.is_empty() { "" } else { " in test" };
                return Err(format!("import cycle not allowed{test}: {chain} imports {resolved}"));
            }
            None => self.visit(f, st)?,
        }
        Ok(resolved)
    }

    /// Finds the package that `path` denotes in an import of `from`.
    fn find(&self, path: &str, from: Option<&Package>) -> Result<Found, String> {
        let mut path = path.to_string();
        if path == "." || path == ".." || path.starts_with("./") || path.starts_with("../") {
            let base = match (&self.local_prefix, from) {
                (Some(p), _) => p.as_str(),
                (None, Some(f)) if self.module.is_some() => &f.path,
                _ => return Err(format!("{path:?} is relative, but relative import paths are not supported in module mode")),
            };
            path = join(base, &path);
        }
        if let Some(source) = self.extra.get(&path) {
            return Ok(Found { path, source: source.clone(), go_version: self.go_version.clone(), in_std: false });
        }
        if path == "C" {
            return Err("import \"C\": cgo is disabled".into());
        }

        let std = |path: String| {
            let dir = self.goroot.join("src").join(&path);
            Found { path, source: Source::Dir(dir), go_version: format!("go1.{}", tags::RELEASE), in_std: true }
        };
        if let Some(f) = from.filter(|f| f.in_std) {
            let vendor = if f.path.starts_with("cmd/") { "cmd/vendor" } else { "vendor" };
            let vendored = format!("{vendor}/{path}");
            if self.std_dir_exists(&vendored) {
                return Ok(std(vendored));
            }
        }
        if let Some(m) = &self.module {
            if let Some(sub) = path.strip_prefix(&m.path).filter(|s| s.is_empty() || s.starts_with('/')) {
                let dir = m.dir.join(sub.trim_start_matches('/'));
                if !dir.is_dir() && self.dependency(&path).is_none() {
                    return Err(format!("package {path} is not in std or module {}", m.path));
                }
                if dir.is_dir() {
                    return Ok(Found { path, source: Source::Dir(dir), go_version: m.go_version.clone(), in_std: false });
                }
            }
        }
        // The first element of a path outside the standard library has a dot. The overlay has
        // such packages as well.
        let dotted = path.split('/').next().is_some_and(|p| p.contains('.'));
        if !dotted && self.std_dir_exists(&path) {
            return Ok(std(path));
        }
        if let Some((m, dir)) = self.dependency(&path) {
            if !m.dir.is_dir() {
                return Err(format!("module {} providing package {path} is not in {}; try: go mod download", m.path, m.dir.display()));
            }
            return Ok(Found { path, source: Source::Dir(dir), go_version: m.go_version.clone(), in_std: false });
        }
        Err(if dotted {
            format!("no required module provides package {path}")
        } else {
            format!("package {path} is not in std ({})", self.goroot.join("src").join(&path).display())
        })
    }

    /// The required module that provides a package, and the directory of the package.
    /// A module that is not in the cache is only returned if no other has the package.
    fn dependency(&self, path: &str) -> Option<(&Module, PathBuf)> {
        let candidates = self.dependencies.iter().filter_map(|m| {
            let sub = path.strip_prefix(&m.path).filter(|s| s.is_empty() || s.starts_with('/'))?;
            Some((m, m.dir.join(sub.trim_start_matches('/'))))
        });
        let candidates: Vec<_> = candidates.collect();
        let found = candidates.iter().find(|(_, d)| d.is_dir()).or_else(|| candidates.iter().find(|(m, _)| !m.dir.is_dir()));
        found.cloned()
    }

    fn std_dir_exists(&self, path: &str) -> bool {
        let valid = !path.is_empty() && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..");
        valid && (self.goroot.join("src").join(path).is_dir() || self.overlay.as_ref().is_some_and(|o| o.join(path).is_dir()))
    }

    /// The names and paths of the files in a directory, with the overlay applied: that of the
    /// package `path` if it is given and not in the standard library.
    fn list(&self, dir: &Path, path: Option<&str>) -> Result<BTreeMap<String, PathBuf>, String> {
        let mut files = BTreeMap::new();
        let mut add = |dir: &Path| -> std::io::Result<()> {
            for e in std::fs::read_dir(dir)? {
                let path = e?.path();
                if let (true, Some(name)) = (path.is_file(), path.file_name().and_then(|n| n.to_str())) {
                    files.insert(name.to_string(), path.clone());
                }
            }
            Ok(())
        };
        let r = add(dir);
        let std = self.goroot.join("src");
        // The packages x/... exist once more in the standard library, below vendor.
        let name = |d: &Path| d.strip_prefix("vendor").map(Into::into).unwrap_or_else(|_| d.to_path_buf());
        let rel = dir.strip_prefix(&std).ok().or(path.map(Path::new)).map(name);
        let over = rel.zip(self.overlay.as_ref()).map(|(rel, o)| o.join(rel));
        match over.filter(|d| d.is_dir()) {
            Some(d) => add(&d),
            None => r,
        }
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        Ok(files)
    }

    /// Test files are only read if `tests` is given; those of the package itself become a part of it.
    fn parse_package(&mut self, f: Found, out: &mut Program, tests: Option<&mut test::Tests>) -> Result<Package, String> {
        let mut p = Package {
            path: f.path, dir: PathBuf::new(), name: String::new(), files: vec![], file_names: vec![], asm_files: vec![],
            cgo: None, go_version: f.go_version, in_std: f.in_std, std_asm: false, imports: BTreeMap::new(),
        };
        // Files that import "C", and those in other languages.
        let (mut cgo_files, mut others) = (vec![], vec![]);
        let imports_c = |f: &File| f.imports.iter().any(|i| i.path == "C");
        let mut tags = self.tags.clone();
        match f.source {
            Source::Files(files) => {
                tags.set("cgo", self.cgo.is_some());
                p.dir = files.first().and_then(|f| f.parent()).map(Into::into).unwrap_or_default();
                for path in files {
                    let src = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    let file = self.parse(&path, &src, out);
                    if imports_c(&file) && self.cgo.is_some() {
                        cgo_files.push((path, file, src));
                    } else {
                        self.add_file(&mut p, path, file);
                    }
                }
                self.run_cgo(&mut p, cgo_files, &others, &tags, out)?;
            }
            Source::Dir(dir) => {
                let mut excluded = false;
                // Only packages of other modules: a program may have a package named "runtime".
                let external = !p.in_std && self.dependency(&p.path).is_some_and(|(_, d)| d == dir);
                let name = p.path.strip_prefix("vendor/").unwrap_or(&p.path);
                let rule = if p.in_std || external { self.rules.get(name) } else { Default::default() };
                if self.cgo.is_some() && (!p.in_std || rule.cgo) {
                    tags.set("cgo", true);
                }
                if rule.noarch {
                    tags.set("amd64", false);
                }
                // Assembly of packages outside the standard library is assembled (design/goasm), so they get theirs, as with gc;
                // the standard library and the packages the overlay adapts keep their portable code. DYIGO_PUREGO=1: as before.
                let adapted = self.overlay.as_ref().is_some_and(|o| o.join(name).is_dir());
                p.std_asm = p.in_std && rule.asm && std::env::var_os("DYIGO_PUREGO").is_none();
                if (!p.in_std && !adapted || p.std_asm) && std::env::var_os("DYIGO_PUREGO").is_none() {
                    tags.set("purego", false);
                    tags.set("noasm", false);
                }
                // The package, its own test files, and its external tests.
                let mut parts: [Part; 3] = Default::default();
                let mut first: Option<(String, String)> = None;
                for (name, path) in self.list(&dir, Some(&p.path).filter(|_| external).map(String::as_str))? {
                    let (go, test) = (name.ends_with(".go"), name.ends_with("_test.go"));
                    let ext = name.rsplit_once('.').map_or("", |n| n.1);
                    let foreign = cgo::foreign(ext).is_some() || matches!(ext, "S" | "sx" | "syso");
                    if !(go || ext == "s" || foreign && !p.in_std | rule.cgo) || name.starts_with(['_', '.']) || test && tests.is_none() {
                        continue;
                    }
                    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
                    let src = if ext == "syso" { vec![] } else { std::fs::read(&path).map_err(|e| err(&e))? };
                    // Those of package runtime with the tag cgo run programs that use it.
                    let wanted = test && rule.only.as_ref().is_some_and(|o| o.contains(&name));
                    if !tags.match_name(&name) || !wanted && !tags.match_header(&src).map_err(|e| err(&e))? {
                        excluded |= go;
                        continue;
                    }
                    let ours = self.overlay.as_ref().is_some_and(|o| path.starts_with(o));
                    let listed = |o: &Vec<String>| o.contains(&name) || test && !o.iter().any(|f| f.ends_with("_test.go"));
                    if !ours && rule.only.as_ref().is_some_and(|o| !listed(o)) {
                        continue;
                    }
                    // An installed distribution has the generated file.
                    if !ours && rule.string.as_ref().is_some_and(|(x, _)| name == format!("z{x}.go")) {
                        continue;
                    }
                    if !go {
                        if foreign { others.push(path) } else { p.asm_files.push(path) }
                        continue;
                    }
                    let mut file = self.parse(&path, &src, out);
                    if imports_c(&file) && !tags.contains("cgo") || file.package.name == "documentation" {
                        excluded = true;
                        continue;
                    }
                    let b = file.package.name.as_str();
                    let external = test && b.ends_with("_test") && first.as_ref().is_none_or(|(a, _)| a != b);
                    let b = if external { &b[..b.len() - "_test".len()] } else { b };
                    let (a, file1) = first.get_or_insert_with(|| (b.into(), name.clone()));
                    if !a.is_empty() && !b.is_empty() && a != b {
                        return Err(format!("found packages {a} ({file1}) and {b} ({name}) in {}", dir.display()));
                    }
                    if imports_c(&file) && test {
                        return Err(format!("use of cgo in test {name} not supported"));
                    }
                    if imports_c(&file) {
                        cgo_files.push((path, file, src));
                        continue;
                    }
                    for (_, var, value) in self.set_strings.iter().filter(|s| s.0 == p.path) {
                        test::set_string(&mut file, var, value.as_bytes(), &mut self.next_id);
                    }
                    let part = &mut parts[usize::from(test) + usize::from(external)];
                    if ours {
                        part.over.add(&mut file);
                        part.ours.push((path, file, src));
                    } else {
                        part.originals.push((path, file, src));
                    }
                }
                if let Some((name, value)) = &rule.string {
                    let value = std::fs::read(self.goroot.join(value)).map_err(|e| format!("{value}: {e}"))?;
                    let path = dir.join(format!("z{name}.go"));
                    let src = format!("package {}\n\nconst {name} = \"\"\n", first.as_ref().map_or("", |f| &f.0)).into_bytes();
                    let mut file = self.parse(&path, &src, out);
                    test::set_string(&mut file, name, &value, &mut self.next_id);
                    parts[0].ours.push((path, file, src));
                }
                p.dir = dir;
                let [files, own_tests, external_tests] = parts.map(Part::files);
                for (path, file, _) in files {
                    self.add_file(&mut p, path, file);
                }
                self.run_cgo(&mut p, cgo_files, &others, &tags, out)?;
                let none = p.files.is_empty();
                match tests {
                    Some(t) if !own_tests.is_empty() || !external_tests.is_empty() => self.add_tests(&mut p, [own_tests, external_tests], t)?,
                    _ if none => {
                        let what = if excluded { "build constraints exclude all Go files in" } else { "no Go files in" };
                        return Err(format!("{what} {}", p.dir.display()));
                    }
                    _ => {}
                }
            }
        }
        Ok(p)
    }

    /// Adds what cgo makes of the files that import "C".
    fn run_cgo(
        &mut self, p: &mut Package, files: Vec<(PathBuf, File, Vec<u8>)>, others: &[PathBuf], tags: &Tags, out: &mut Program,
    ) -> Result<(), String> {
        if files.is_empty() {
            let ext = |f: &PathBuf| f.extension().and_then(|e| cgo::foreign(e.to_str()?));
            if let Some((f, lang)) = others.iter().find_map(|f| Some((f, ext(f)?))) {
                let name = f.file_name().unwrap().to_string_lossy();
                return Err(format!("package {}: {lang} source files not allowed when not using cgo or SWIG: {name}", p.path));
            }
            let objects: Vec<_> = others.iter().filter(|f| f.extension().is_some_and(|e| e == "syso")).cloned().collect();
            if !objects.is_empty() {
                p.cgo = Some(cgo::Build::of_objects(objects));
            }
            return Ok(());
        }
        if !out.syntax_errors.is_empty() {
            // Reported with better positions than by cgo.
            files.into_iter().for_each(|(path, file, _)| self.add_file(p, path, file));
            return Ok(());
        }
        let inputs: Vec<_> = files.iter().map(|(path, file, src)| cgo::Input { path, file, src }).collect();
        let others: Vec<_> = others.iter().cloned().chain(std::mem::take(&mut p.asm_files)).collect();
        let cgo = self.cgo.clone().expect("cgo is enabled");
        let (generated, build) = cgo.run(&p.path, &p.dir, &inputs, &others, tags)?;
        for path in generated {
            let src = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let file = self.parse(&path, &src, out);
            self.add_file(p, path, file);
        }
        p.cgo = Some(build);
        Ok(())
    }

    fn add_file(&mut self, p: &mut Package, path: PathBuf, file: File) {
        if p.name.is_empty() {
            p.name = file.package.name.clone();
        }
        // The checker keeps references into the tree; `free_front_end` of the driver frees it.
        p.files.push(Box::leak(Box::new(file)));
        p.file_names.push(path);
    }

    fn parse(&mut self, path: &Path, src: &[u8], out: &mut Program) -> File {
        let base = self.source_map.borrow_mut().add(&path.display().to_string(), src);
        let (file, errors) = parse(src, base, &mut self.next_id);
        out.syntax_errors.extend(errors);
        file
    }
}

/// Some of the files of a package, with their sources.
#[derive(Default)]
struct Part {
    over: overlay::Declared,
    ours: Vec<(PathBuf, File, Vec<u8>)>,
    originals: Vec<(PathBuf, File, Vec<u8>)>,
}

impl Part {
    /// The files with the overlay applied.
    fn files(mut self) -> Vec<(PathBuf, File, Vec<u8>)> {
        for (_, file, _) in &mut self.originals {
            self.over.remove_from(file);
        }
        self.ours.append(&mut self.originals);
        self.ours
    }
}

/// path.Join for import paths.
fn join(base: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = base.split('/').collect();
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => drop(parts.pop()),
            p => parts.push(p),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined() {
        assert_eq!(join("test", "./a"), "test/a");
        assert_eq!(join("m/x", "../y/z"), "m/y/z");
    }
}
