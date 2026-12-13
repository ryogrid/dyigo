//! Locates libLLVM. Only the shared library is needed, not the dev package.
use std::{env, path::Path};

const SUPPORTED: &str = "18";

fn main() {
    println!("cargo:rerun-if-env-changed=DYIGO_LLVM_LIB");
    let mut candidates = vec![];
    if let Ok(p) = env::var("DYIGO_LLVM_LIB") {
        candidates.push(p);
    }
    for dir in [format!("/usr/lib/llvm-{SUPPORTED}/lib"), "/usr/lib/x86_64-linux-gnu".into(), "/usr/lib64".into()] {
        candidates.push(format!("{dir}/libLLVM.so.{SUPPORTED}.1"));
        candidates.push(format!("{dir}/libLLVM-{SUPPORTED}.so"));
    }
    let Some(found) = candidates.iter().find(|p| Path::new(p).exists()) else {
        panic!("libLLVM {SUPPORTED} not found; install libllvm{SUPPORTED} or set DYIGO_LLVM_LIB to the .so file");
    };
    let path = Path::new(found);
    println!("cargo:rustc-link-search=native={}", path.parent().unwrap().display());
    println!("cargo:rustc-link-lib=dylib:+verbatim={}", path.file_name().unwrap().to_str().unwrap());
}
