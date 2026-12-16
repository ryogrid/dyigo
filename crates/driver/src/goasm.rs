//! Go assembly of packages outside the standard library (design/goasm): gc's assembler writes Go objects, `dyigo_goobj` converts them
//! to ELF; the functions they define get ABI0 wrappers in the lowering.

use super::*;
use dyigo_goobj::{Def, Names, Target};
use std::sync::Mutex;

/// A package with assembly files.
pub struct AsmPackage {
    pub path: String,
    pub files: Vec<PathBuf>,
}

static PACKAGES: Mutex<Vec<AsmPackage>> = Mutex::new(vec![]);

/// Notes the packages of the program that have assembly. Those of the standard library and those the overlay adapts have
/// replacements there and in the runtime; in packages with `import "C"` the loader has given `.s` files to the C compiler already.
pub fn collect(packages: &[dyigo_load::Package]) {
    let mut list = PACKAGES.lock().unwrap();
    list.clear();
    // Packages that the overlay adapts (golang.org/x/sys/unix, x/sys/cpu) have their assembly replaced there.
    let adapted = |p: &dyigo_load::Package| overlay().join(&p.path).is_dir();
    for p in packages.iter().filter(|p| (!p.in_std && !adapted(p) || p.std_asm) && !p.asm_files.is_empty()) {
        // cmd/go assembles package main with -p main.
        let path = if p.name == "main" { "main".to_string() } else { p.path.clone() };
        list.push(AsmPackage { path, files: p.asm_files.clone() });
    }
}

/// gc's assembler and the directory of its headers (textflag.h).
fn tool() -> Result<(PathBuf, PathBuf), String> {
    let at = |root: PathBuf| (root.join("pkg/tool/linux_amd64/asm"), root.join("pkg/include"));
    let found = match std::env::var_os("DYIGO_ASM") {
        Some(t) => {
            let t = PathBuf::from(t);
            let root = t.ancestors().nth(4).map(Path::to_path_buf).unwrap_or_default();
            (t, root.join("pkg/include"))
        }
        None => {
            let own = at(goroot());
            if own.0.exists() { own } else { at(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle")) }
        }
    };
    if !found.0.exists() {
        return Err("Go assembly needs gc's assembler of go1.27.4: run tools/build-oracle.sh or set DYIGO_ASM".into());
    }
    Ok(found)
}

/// The arguments for gc's assembler, as cmd/go gives them, with `go_asm.h` in `include`.
fn args(o: &Options, pkg: &str, include: &Path) -> Result<Vec<String>, String> {
    let (_, headers) = tool()?;
    let p = pkg;
    Ok(vec![
        "-p".into(), p.into(), "-I".into(), include.display().to_string(), "-I".into(), headers.display().to_string(),
        "-D".into(), "GOOS_linux".into(), "-D".into(), "GOARCH_amd64".into(), "-D".into(), format!("GOAMD64_v{}", o.go_level()),
    ])
}

/// Variables of Go that assembly refers to, by gc's name.
static VARIABLES: Mutex<Vec<String>> = Mutex::new(vec![]);
/// `go_asm.h` by package, from the lowering.
static HEADERS: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);

/// Notes the globals that assembly uses (found by the lowering), for the names in the converted objects.
pub fn variables(p: &dyigo_tir::Program) {
    *VARIABLES.lock().unwrap() = p.asm_globals.iter().map(|g| p.globals[*g as usize].symbol.clone()).collect();
    *HEADERS.lock().unwrap() = p.asm_headers.clone();
}

/// The functions that the program's assembly defines and the symbols it refers to, as dyigo's symbols ("path.f"). Runs
/// `asm -gensymabis` for each package.
pub fn definitions(o: &Options) -> Result<dyigo_lower::Assembly, String> {
    let list = PACKAGES.lock().unwrap();
    let mut found = dyigo_lower::Assembly::default();
    if list.is_empty() {
        return Ok(found);
    }
    let (asm, _) = tool()?;
    let dir = temp_name("dyigo-asm");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("go_asm.h"), "").map_err(|e| e.to_string())?;
    for p in list.iter() {
        let out = Command::new(&asm).args(args(o, &p.path, &dir)?).arg("-gensymabis").arg("-o").arg(dir.join("symabis")).args(&p.files).output();
        let out = out.map_err(|e| format!("cannot run {}: {e}", asm.display()))?;
        if !out.status.success() {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("# {}\n{}", p.path, String::from_utf8_lossy(&out.stderr)));
        }
        for line in std::fs::read_to_string(dir.join("symabis")).unwrap_or_default().lines() {
            match line.split_whitespace().collect::<Vec<_>>()[..] {
                ["def", name, "ABI0"] => drop(found.defs.insert(dyigo_goobj::unescape(name))),
                ["ref", name, "ABI0"] if !name.starts_with("runtime.") => found.refs.push(dyigo_goobj::unescape(name)),
                _ => {}
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    found.packages = list.iter().map(|p| p.path.clone()).collect();
    found.refs.sort();
    found.refs.dedup();
    Ok(found)
}

/// dyigo's names for the symbols of a converted object of package `pkg`, from file `file`.
struct Naming {
    file: u64,
}

/// The runtime's ABI0 entries for symbols that assembly uses (design/goasm/03).
fn runtime_entry(name: &str) -> Option<&'static str> {
    Some(match name {
        "runtime.memmove" => "rt_abi0_memmove",
        "runtime.morestack_noctxt" => "rt_abi0_morestack_noctxt",
        "runtime.morestack" => "rt_abi0_morestack",
        _ => return None,
    })
}

impl Names for Naming {
    fn def(&self, d: &Def) -> String {
        let name = dyigo_goobj::unescape(&d.name);
        if d.local {
            format!("{name}.{:016x}", self.file)
        } else if d.kind == dyigo_goobj::Kind::Text {
            format!("{name}.abi0")
        } else {
            format!("var.{name}")
        }
    }
    fn reference(&self, t: &Target) -> Result<String, String> {
        let name = dyigo_goobj::unescape(&t.name);
        if name.starts_with("runtime.") {
            return runtime_entry(&name).map(String::from).ok_or_else(|| format!("assembly that uses {name} is not supported"));
        }
        if VARIABLES.lock().unwrap().contains(&name) {
            return Ok(format!("var.{name}"));
        }
        Ok(format!("{name}.abi0"))
    }
    fn tls_g(&self) -> String {
        "rt_tls_g".into()
    }
}

/// Assembles the program's assembly into ELF objects in `dir`.
pub fn assemble(o: &Options, dir: &Path) -> Result<Vec<PathBuf>, String> {
    let list = PACKAGES.lock().unwrap();
    let mut objs = vec![];
    if list.is_empty() {
        return Ok(objs);
    }
    let (asm, _) = tool()?;
    let include = dir.join("goasm");
    std::fs::create_dir_all(&include).map_err(|e| e.to_string())?;
    std::fs::write(include.join("go_asm.h"), "").map_err(|e| e.to_string())?;
    let headers = HEADERS.lock().unwrap();
    for (i, p) in list.iter().enumerate() {
        // Each package its own go_asm.h.
        let include = include.join(i.to_string());
        std::fs::create_dir_all(&include).map_err(|e| e.to_string())?;
        let header = headers.iter().find(|h| h.0 == p.path).map_or("", |h| h.1.as_str());
        std::fs::write(include.join("go_asm.h"), header).map_err(|e| e.to_string())?;
        for (j, f) in p.files.iter().enumerate() {
            let goobj = include.join(format!("{i}.{j}.go.o"));
            let out = Command::new(&asm).args(args(o, &p.path, &include)?).arg("-o").arg(&goobj).arg(f).output();
            let out = out.map_err(|e| format!("cannot run {}: {e}", asm.display()))?;
            if !out.status.success() {
                return Err(format!("# {}\n{}", p.path, String::from_utf8_lossy(&out.stderr)));
            }
            let bytes = std::fs::read(&goobj).map_err(|e| e.to_string())?;
            let obj = dyigo_goobj::read(&bytes).map_err(|e| format!("{}: {e}", f.display()))?;
            let file = f.to_string_lossy().bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
            let elf = dyigo_goobj::to_elf(&obj, &Naming { file }).map_err(|e| format!("{}: {e}", f.display()))?;
            let out = include.join(format!("{i}.{j}.o"));
            std::fs::write(&out, elf).map_err(|e| e.to_string())?;
            objs.push(out);
        }
    }
    Ok(objs)
}
