//! Collects definitions and distributes them over LLVM modules, so that
//! packages can be compiled in parallel and unchanged ones taken from a cache.

use crate::{Emit, Module};
use dyigo_syntax::hash::HashMap;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::Mutex;

pub(crate) struct Def {
    unit: String,
    /// Taken when its module is made, unless others can import it.
    text: Mutex<String>,
    importable: bool,
    /// What other modules declare.
    pub(crate) decl: String,
    scope: Option<Scope>,
}

/// What the debug information says about a function.
pub(crate) struct Scope {
    pub name: String,
    pub linkage_name: String,
    /// That of the function, and others that parts of it claim to be from, with the number of the
    /// inlined function that the part belongs to.
    pub files: Vec<(String, usize)>,
    pub inlines: Vec<Inline>,
    pub locations: Vec<Location>,
    pub line: usize,
    /// Made by the compiler.
    pub artificial: bool,
}

/// The position of instructions: line and column, and indices of the file and of the inlined
/// function.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Location {
    pub at: (usize, usize),
    pub file: usize,
    pub inline: usize,
}

/// A function inlined into another one.
pub(crate) struct Inline {
    pub name: String,
    pub linkage_name: String,
    pub file: String,
    pub line: usize,
    pub artificial: bool,
    /// Line and column of the call, its scope, and the number of the inlined function around it.
    pub at: (usize, usize),
    pub scope: usize,
    pub outer: usize,
}

/// The number of the metadata for a branch that is hardly ever taken.
pub const UNLIKELY: usize = 9;

/// LLVM inlines a local function with a single call whatever its size. With functions whose text is longer than this,
/// little is saved, and callers can become huge.
const MAX_LOCAL: usize = 24 << 10;
/// See `Modules::popular`.
const MAX_CALLERS: u32 = 1000;
/// Functions per module; larger packages are split by file, so that most of
/// their modules are the same for programs that use different parts of them.
const MAX_FUNCS: usize = 300;
/// Functions of other modules up to this length of text, about 70 bytes for an instruction, are there
/// for LLVM to inline them. The limit becomes smaller for those that only such functions call, as in
/// LLVM's ThinLTO.
const IMPORT: usize = 16 << 10;
/// Files of package runtime that form one module: the allocator, its callers and what they call often, so
/// that it is inlined.
const MEMORY: [&str; 24] = [
    "malloc.go", "malloc_generated.go", "malloc_tables_generated.go", "mcache.go", "mcentral.go", "mbitmap.go", "mheap.go", "mwbbuf.go",
    "mbarrier.go", "msize.go", "mgc.go", "mgcmark.go", "mgcmark_greenteagc.go", "mgcwork.go", "mgcsweep.go", "mfixalloc.go", "slice.go",
    "string.go", "iface.go", "runtime1.go", "stubs.go", "lockrank_off.go", "gc_dyigo.go", "type.go",
];
const DATALAYOUT: &str = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";

/// Stands for the debug information of the function in its text.
pub(crate) const SUBPROGRAM: &str = "!SUBPROGRAM.";
/// Stands for location number `i` of the function.
pub(crate) fn location(i: usize) -> String {
    format!("!LOC{i}.")
}
/// Replaces what these return by numbers of metadata; `first` is that of location 0.
fn resolve(text: &str, subprogram: usize, first: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('!') {
        out += &rest[..=i];
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix(&SUBPROGRAM[1..]) {
            write!(out, "{subprogram}").unwrap();
            rest = r;
        } else if let Some((n, r)) = rest.strip_prefix("LOC").and_then(|r| r.split_once('.')) {
            if let Ok(n) = n.parse::<usize>() {
                write!(out, "{}", first + n).unwrap();
                rest = r;
            }
        }
    }
    out + rest
}

/// A symbol without the quotes that plain names do not need.
pub(crate) fn key(sym: &str) -> String {
    let s = sym.trim_start_matches('@');
    s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s).to_string()
}

/// All symbols used in a text.
fn references(text: &str, out: &mut BTreeSet<String>) {
    let mut rest = text;
    while let Some(i) = rest.find('@') {
        rest = &rest[i + 1..];
        if let Some(q) = rest.strip_prefix('"') {
            let end = q.find('"').unwrap_or(q.len());
            out.insert(q[..end].to_string());
            rest = &q[end..];
        } else {
            let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "._$-".contains(c))).unwrap_or(rest.len());
            if end > 0 {
                out.insert(rest[..end].to_string());
            }
            rest = &rest[end..];
        }
    }
}

/// Definitions of intrinsics.ll by symbol.
pub(crate) fn intrinsics(level: u8) -> HashMap<String, String> {
    let mut map = HashMap::default();
    let more = if level >= 3 { include_str!("intrinsics_v3.ll") } else { "" };
    for part in include_str!("intrinsics.ll").split("\ndefine ").skip(1).chain(more.split("\ndefine ").skip(1)) {
        let end = part.find("\n}").expect("unterminated intrinsic") + 2;
        let mut refs = BTreeSet::new();
        references(&part[..part.find('(').unwrap()], &mut refs);
        map.insert(refs.into_iter().next().unwrap(), format!("define internal {} {}", crate::runtime::CC, part[..end].replacen(" {", " alwaysinline nounwind \"gc-leaf-function\" {", 1)));
    }
    map
}

impl Def {
    /// See `Emit::drop_checks`.
    pub fn drop_check(&mut self) {
        let text = self.text.get_mut().unwrap();
        *text = text.replacen("\"split-stack\"", "\"gc-leaf-function\"", 1);
        self.decl = self.decl.replacen(" nounwind", " nounwind \"gc-leaf-function\"", 1);
    }
    /// A function without debug information.
    pub fn plain(unit: &str, text: &str, decl: &str) -> Def {
        Def { unit: unit.into(), text: Mutex::new(text.into()), importable: false, decl: decl.into(), scope: None }
    }
}

impl Emit {
    /// Adds a constant or variable. `kind` is "constant " or "global ".
    pub(crate) fn define(&mut self, sym: &str, kind: &str, body: &str) {
        let k = key(sym);
        self.defined.insert(sym.to_string());
        let text = format!("{sym} = hidden {kind}{body}\n");
        let decl = format!("{sym} = external hidden {kind}i8\n");
        self.defs.insert(k, Def { unit: "data".into(), text: Mutex::new(text), importable: false, decl, scope: None });
    }
    pub(crate) fn define_func(&mut self, sym: &str, package: &str, text: String, decl: String, scope: Scope) {
        *self.unit_sizes.entry(package.to_string()).or_default() += 1;
        let unit = package.to_string();
        // Code of the runtime stays there: elsewhere its loops would get polls, with which it does not reckon.
        let importable = text.len() <= IMPORT && !text[..text.find('\n').unwrap_or(0)].contains(" noinline") && !crate::in_runtime(package);
        self.defs.insert(key(sym), Def { unit, text: Mutex::new(text), importable, decl, scope: Some(scope) });
    }

    pub(crate) fn modules(self, call_graph: Vec<(String, String, i64)>) -> Modules {
        let mut units: BTreeMap<String, Vec<(&String, &Def)>> = BTreeMap::new();
        let mut file_sizes: HashMap<&str, usize> = HashMap::default();
        for Scope { files, .. } in self.defs.values().filter_map(|d| d.scope.as_ref()) {
            *file_sizes.entry(&files[0].0).or_default() += 1;
        }
        for (k, d) in &self.defs {
            let mut unit = d.unit.clone();
            if let Some(Scope { files, .. }) = &d.scope {
                let file = &files[0].0;
                let n = self.unit_sizes[&unit].div_ceil(MAX_FUNCS) as u128;
                // Generated files can be huge.
                let by = if file_sizes[file.as_str()] > 2 * MAX_FUNCS { k } else { file };
                if unit == "runtime" && MEMORY.contains(&file.rsplit('/').next().unwrap()) {
                    unit += ".memory";
                } else {
                    write!(unit, ".{}", crate::hash128(by.as_bytes()) % n).unwrap();
                }
            }
            units.entry(unit).or_default().push((k, d));
        }
        let mut runtime: HashMap<String, &'static str> = HashMap::default();
        for line in crate::runtime::RUNTIME.lines().filter(|l| !l.is_empty()) {
            let mut r = BTreeSet::new();
            references(&line[..line.find('(').unwrap_or(line.len())], &mut r);
            runtime.insert(r.into_iter().next().unwrap(), line);
        }
        let size = |keys: &[String]| keys.iter().map(|k| self.defs[k].text.lock().unwrap().len()).sum();
        let units = units.into_iter().map(|(name, defs)| (name, defs.into_iter().map(|d| d.0.clone()).collect::<Vec<_>>()));
        let mut units: Vec<_> = units.map(|(name, keys)| Unit { size: size(&keys), name, keys, imports: vec![] }).collect();
        let list: Vec<&String> = self.defs.keys().collect();
        let index: HashMap<&str, u32> = list.iter().enumerate().map(|(i, k)| (k.as_str(), i as u32)).collect();
        let defs: Vec<&Def> = self.defs.values().collect();
        let refs = all_references(&defs, &index);
        // Functions that other modules or C code and crates/rt refer to.
        let mut shared = vec![false; defs.len()];
        for f in &self.p.called {
            if let Some(i) = index.get(self.p.funcs[*f as usize].symbol.as_str()) {
                shared[*i as usize] = true;
            }
        }
        let mut callers = vec![0; defs.len()];
        refs.iter().flat_map(|r| r.iter()).for_each(|r| callers[*r as usize] += 1);
        let popular = list.iter().zip(&callers).filter(|(_, n)| **n > MAX_CALLERS).map(|(k, _)| k.to_string()).collect();
        let mut unit_of = vec![0; defs.len()];
        for (n, u) in units.iter().enumerate() {
            u.keys.iter().for_each(|k| unit_of[index[k.as_str()] as usize] = n);
        }
        // Functions that only one other module refers to move there.
        const MAX_SIZE: usize = 30 << 20;
        for _ in 0..4 {
            const NONE: usize = usize::MAX;
            const SEVERAL: usize = usize::MAX - 1;
            let mut user = vec![NONE; defs.len()];
            for (i, r) in refs.iter().enumerate() {
                for r in r.iter().filter(|r| **r as usize != i) {
                    let u = &mut user[*r as usize];
                    *u = if *u == NONE || *u == unit_of[i] { unit_of[i] } else { SEVERAL };
                }
            }
            let mut moved = 0;
            for (i, u) in user.into_iter().enumerate() {
                let size = defs[i].text.lock().unwrap().len();
                // Nor does other code move into the runtime.
                let stays = u < SEVERAL && (crate::in_runtime(&defs[i].unit) || crate::in_runtime(package(&units[u].name)));
                if u < SEVERAL && !stays && u != unit_of[i] && defs[i].scope.is_some() && !shared[i] && units[u].name != "data" && units[u].size + size < MAX_SIZE {
                    units[u].size += size;
                    units[unit_of[i]].size -= size;
                    unit_of[i] = u;
                    moved += 1;
                }
            }
            if moved == 0 {
                break;
            }
        }
        units.iter_mut().for_each(|u| u.keys.clear());
        list.iter().zip(&unit_of).for_each(|(k, u)| units[*u].keys.push(k.to_string()));
        for (n, u) in units.iter_mut().enumerate() {
            let own: Vec<u32> = u.keys.iter().map(|k| index[k.as_str()]).collect();
            let imports = imports(&own, &defs, &refs);
            for i in own.iter().chain(&imports) {
                refs[*i as usize].iter().filter(|r| unit_of[**r as usize] != n).for_each(|r| shared[*r as usize] = true);
            }
            u.imports = imports.iter().map(|i| list[*i as usize].clone()).collect();
        }
        if std::env::var_os("DYIGO_TIMES").is_some() {
            let n = defs.iter().filter(|d| d.scope.is_some()).count();
            let l = defs.iter().zip(&shared).filter(|(d, s)| d.scope.is_some() && !**s).count();
            eprintln!("{l} of {n} functions are local");
        }
        let local = list.iter().zip(&defs).zip(&shared).filter(|((k, d), s)| !**s && d.scope.is_some() && !k.starts_with("rt_") && d.text.lock().unwrap().len() <= MAX_LOCAL);
        let local = local.map(|((k, _), _)| k.to_string()).collect();
        Modules { units, defs: self.defs, intrinsics: self.intrinsics, externals: self.externals, runtime, call_graph, local, popular }
    }
}

/// The package of a module.
fn package(module: &str) -> &str {
    module.rsplit_once('.').map_or(module, |m| m.0)
}

/// The definitions that each one refers to.
fn all_references(defs: &[&Def], index: &HashMap<&str, u32>) -> Vec<Vec<u32>> {
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
    let size = defs.len().div_ceil(jobs).max(1);
    let find = |d: &&Def| {
        let mut names = BTreeSet::new();
        references(&d.text.lock().unwrap(), &mut names);
        names.iter().filter_map(|n| index.get(n.as_str()).copied()).collect()
    };
    std::thread::scope(|s| {
        let parts: Vec<_> = defs.chunks(size).map(|c| s.spawn(move || c.iter().map(find).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    })
}

/// The functions that a module with the definitions `own` imports.
fn imports(own: &[u32], defs: &[&Def], refs: &[Vec<u32>]) -> Vec<u32> {
    let mut seen: dyigo_syntax::hash::HashSet<u32> = own.iter().copied().collect();
    let functions = own.iter().filter(|i| defs[**i as usize].scope.is_some());
    let mut todo: BTreeSet<u32> = functions.flat_map(|i| &refs[*i as usize]).copied().collect();
    let (mut limit, mut out) = (IMPORT, vec![]);
    while !todo.is_empty() {
        let mut next = BTreeSet::new();
        for i in todo {
            let d = defs[i as usize];
            if d.importable && d.text.lock().unwrap().len() <= limit && seen.insert(i) {
                next.extend(&refs[i as usize]);
                out.push(i);
            }
        }
        todo = next;
        limit = limit * 7 / 10;
    }
    out
}

struct Unit {
    name: String,
    /// Symbols of its definitions.
    keys: Vec<String>,
    /// About the length of its text.
    size: usize,
    /// Functions of other modules that it has copies of.
    imports: Vec<String>,
}

/// The modules of a program. Their texts are large, so each is made only when it is wanted.
pub struct Modules {
    units: Vec<Unit>,
    defs: BTreeMap<String, Def>,
    intrinsics: HashMap<String, String>,
    externals: HashMap<String, String>,
    runtime: HashMap<String, &'static str>,
    /// Functions that only their own module refers to. LLVM can remove them, and knows all their calls.
    local: dyigo_syntax::hash::HashSet<String>,
    /// Functions that very many others call.
    popular: dyigo_syntax::hash::HashSet<String>,
    /// Calls by symbols, with weights from a profile.
    pub call_graph: Vec<(String, String, i64)>,
}

impl Modules {
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.units.len()
    }
    /// About the size of the text of a module.
    pub fn size(&self, i: usize) -> usize {
        self.units[i].size
    }
    /// The text of a module, which can be had only once.
    pub fn make(&self, i: usize) -> Module {
        let Unit { name, keys, imports, .. } = &self.units[i];
        let defs: Vec<(&String, &Def)> = keys.iter().chain(imports).map(|k| (k, &self.defs[k])).collect();
        let mut ir = format!("target datalayout = \"{DATALAYOUT}\"\ntarget triple = \"x86_64-unknown-linux-gnu\"\n");
        let mut work = BTreeSet::new();
        let mut meta = String::new();
        let mut files: HashMap<&str, usize> = HashMap::default();
        let mut inlined: HashMap<(&String, &String, usize), usize> = HashMap::default();
        let mut next = 10;
        for (i, (key, d)) in defs.iter().enumerate() {
            let mut text = d.text.lock().unwrap();
            let text = if self.local.contains(*key) {
                std::mem::take(&mut *text).replacen("define hidden ", "define internal ", 1)
            } else if i >= keys.len() {
                let text = text.replacen("define ", "define available_externally ", 1);
                // LLVM would give functions of the runtime polls if it inlined one that has them.
                if crate::in_runtime(package(name)) { text.replacen(crate::runtime::GC, "", 1) } else { text }
            } else if d.importable {
                text.clone()
            } else {
                std::mem::take(&mut *text)
            };
            // The limit that LLVM has by itself; ours would make too many copies.
            let text = if self.popular.contains(*key) {
                text.replacen(" section \"", " \"function-inline-threshold\"=\"225\" section \"", 1)
            } else {
                text
            };
            references(&text, &mut work);
            let Some(Scope { name: func, linkage_name, files: names, line, artificial, inlines, locations }) = &d.scope else {
                ir += &text;
                continue;
            };
            let mut file = |file, next: &mut usize, meta: &mut String| {
                *files.entry(file).or_insert_with(|| {
                    *next += 1;
                    let (dir, base) = file.rsplit_once('/').unwrap_or(("", file));
                    writeln!(meta, "!{next} = !DIFile(filename: \"{}\", directory: \"{}\")", crate::escape(base.as_bytes()), crate::escape(dir.as_bytes())).unwrap();
                    *next
                })
            };
            let f = file(&names[0].0, &mut next, &mut meta);
            let subprogram = |name: &str, linkage_name: &str, f: usize, line: usize, artificial: bool, next: &mut usize, meta: &mut String| {
                *next += 1;
                let flags = if artificial { ", flags: DIFlagArtificial" } else { "" };
                writeln!(
                    meta,
                    "!{next} = distinct !DISubprogram(name: \"{name}\", linkageName: \"{linkage_name}\", scope: !{f}, file: !{f}, line: {line}, type: !3, \
                     scopeLine: {line}{flags}, spFlags: DISPFlagDefinition, unit: !1)"
                )
                .unwrap();
                *next
            };
            // Scope and file of the function and of those inlined into it.
            let mut outer = vec![(subprogram(func, linkage_name, f, *line, *artificial, &mut next, &mut meta), &names[0].0)];
            for x in inlines {
                let id = match inlined.get(&(&x.linkage_name, &x.file, x.line)) {
                    Some(id) => *id,
                    None => {
                        let f = file(&x.file, &mut next, &mut meta);
                        let id = subprogram(&x.name, &x.linkage_name, f, x.line, x.artificial, &mut next, &mut meta);
                        inlined.insert((&x.linkage_name, &x.file, x.line), id);
                        id
                    }
                };
                outer.push((id, &x.file));
            }
            let mut scopes = vec![];
            for (name, inline) in names {
                let (id, own) = outer[*inline];
                if name == own {
                    scopes.push(id);
                    continue;
                }
                let f = file(name, &mut next, &mut meta);
                next += 1;
                writeln!(meta, "!{next} = !DILexicalBlockFile(scope: !{id}, file: !{f}, discriminator: 0)").unwrap();
                scopes.push(next);
            }
            let calls: Vec<_> = (0..=inlines.len()).map(|i| next + i).collect();
            next += inlines.len();
            for (x, id) in inlines.iter().zip(&calls[1..]) {
                let scope = scopes[x.scope];
                let at = if x.outer == 0 { String::new() } else { format!(", inlinedAt: !{}", calls[x.outer]) };
                writeln!(meta, "!{id} = distinct !DILocation(line: {}, column: {}, scope: !{scope}{at})", x.at.0, x.at.1).unwrap();
            }
            let first = next + 1;
            next += locations.len();
            for (i, l) in locations.iter().enumerate() {
                let at = if l.inline == 0 { String::new() } else { format!(", inlinedAt: !{}", calls[l.inline]) };
                writeln!(meta, "!{} = !DILocation(line: {}, column: {}, scope: !{}{at})", first + i, l.at.0, l.at.1, scopes[l.file]).unwrap();
            }
            ir += &resolve(&text, outer[0].0, first);
        }
        let own: BTreeSet<&String> = defs.iter().map(|d| d.0).collect();
        let mut done = BTreeSet::new();
        while let Some(s) = work.pop_first() {
            if own.contains(&s) || !done.insert(s.clone()) {
                continue;
            }
            // Functions of the runtime library do not look at the stack guard, whatever their names are: those of
            // sync/atomic are in it, too.
            let leaf = if s.starts_with("rt_") || self.externals.contains_key(&s) { " \"gc-leaf-function\"" } else { "" };
            if let Some(d) = self.defs.get(&s) {
                // The value of a read-only global names other symbols.
                if d.decl.contains(" available_externally ") {
                    references(&d.decl, &mut work);
                }
                ir += &d.decl;
            } else if let Some(d) = self.intrinsics.get(&s) {
                references(d, &mut work);
                ir += d;
                ir.push('\n');
            } else if let Some(d) = self.runtime.get(&s) {
                write!(ir, "{d}{}\n", if d.starts_with("declare") { leaf } else { "" }).unwrap();
            } else if let Some(d) = self.externals.get(&s) {
                write!(ir, "{}{}\n", d.trim_end(), if d.starts_with("declare") { leaf } else { "" }).unwrap();
            } else {
                panic!("undefined symbol {s:?} in module {name}");
            }
        }
        if !meta.is_empty() {
            ir += crate::runtime::POLL;
            let f = files.values().min().unwrap();
            write!(
                ir,
                "!llvm.dbg.cu = !{{!1}}\n!llvm.module.flags = !{{!4, !5}}\n\
                 !1 = distinct !DICompileUnit(language: DW_LANG_Go, file: !{f}, producer: \"dyigo\", isOptimized: true, runtimeVersion: 0, \
                 emissionKind: FullDebug, nameTableKind: None)\n!2 = !{{null}}\n!3 = !DISubroutineType(types: !2)\n\
                 !4 = !{{i32 2, !\"Debug Info Version\", i32 3}}\n!5 = !{{i32 7, !\"Dwarf Version\", i32 4}}\n!{UNLIKELY} = !{{!\"branch_weights\", i32 1, i32 100000}}\n{meta}"
            )
            .unwrap();
        }
        Module { name: name.clone(), ir }
    }
}

/// Symbols of the functions that code generation implements itself.
pub fn intrinsic_names(level: u8) -> dyigo_syntax::hash::HashSet<String> {
    intrinsics(level).into_keys().collect()
}
