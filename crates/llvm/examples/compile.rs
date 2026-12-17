//! compile file.ll [level]: compiles a module as dyigo does (to reproduce crashes of LLVM; DYIGO_DUMP_MODULES writes modules).
//! With PRINT set, it prints the module after LLVM's passes and dyigo's own.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ir = std::fs::read_to_string(&args[1]).expect("read");
    let level = args.get(2).map_or(dyigo_llvm::ZEN3, |l| l.parse().unwrap());
    let t = dyigo_llvm::Target::level(dyigo_llvm::OptLevel::Default, level);
    let out = std::env::temp_dir().join(format!("compile-{}.o", std::process::id()));
    let print = std::env::var_os("PRINT").is_some();
    match dyigo_llvm::compile("m", ir, &t, Some(&out), print) {
        Ok(Some(text)) => print!("{text}"),
        Ok(None) => println!("ok"),
        Err(e) => println!("error: {e}"),
    }
    let _ = std::fs::remove_file(out);
}
