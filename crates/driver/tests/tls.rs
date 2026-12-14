//! LLVM keeps addresses of thread-local variables in registers across calls, but a goroutine can
//! return from a call on another thread (risk R10). So code that runs on goroutines must access its
//! thread only by single instructions with the segment register, see crates/rt/src/asm.rs.
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn no_addresses_of_thread_locals() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dyigo = PathBuf::from(env!("CARGO_BIN_EXE_dyigo"));
    for opt in [None, Some("-O0")] {
        let exe = std::env::temp_dir().join(format!("dyigo-tls-{}", std::process::id()));
        let b = Command::new(&dyigo).arg("build").args(opt).arg("-o").arg(&exe).arg(root.join("tests/diff/conc.go")).output().unwrap();
        assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
        let d = Command::new("objdump").args(["-d", "--no-show-raw-insn"]).arg(&exe).output().unwrap();
        std::fs::remove_file(&exe).unwrap();
        let text = String::from_utf8_lossy(&d.stdout);
        let (mut function, mut checks, mut current) = ("", 0, 0);
        for l in text.lines() {
            if let Some((_, f)) = l.split_once(" <").filter(|_| l.ends_with(">:")) {
                function = f;
            }
            // Those of the standard library of Rust never switch threads.
            let ours = !function.starts_with("_R") || function.contains("dyigo_rt");
            if !ours || !(l.contains("%fs:") || l.contains("__tls_get_addr")) {
                continue;
            }
            checks += l.contains("%fs:0x70,") as usize;
            current += l.contains("%fs:0xffffffffffff") as usize;
            // The address of the stack guard, for other threads, and a hash table. They do not call the
            // scheduler. thread_main can contain minit; it stays on its thread, as all of g0 does.
            let allowed = ["guard_address", "4proc5minit", "4proc11thread_main", "6symtab5table"].iter().any(|f| function.contains(f));
            assert!(l.contains("%fs:0x70") || l.contains("%fs:0xffffffffffff") || allowed, "{opt:?}: {function}: {l}");
        }
        assert!(checks > 100 && current > 10, "{checks} {current}");
    }
}
