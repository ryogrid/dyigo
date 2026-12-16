use super::*;
use std::path::PathBuf;

/// gc's assembler of the oracle, if it has been built (tools/build-oracle.sh).
fn oracle() -> Option<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle");
    root.join("pkg/tool/linux_amd64/asm").exists().then_some(root)
}

/// Assembles `src` as package `pkg` and returns the object.
pub(crate) fn assemble(pkg: &str, src: &str) -> Option<Vec<u8>> {
    let root = oracle()?;
    let dir = std::env::temp_dir().join(format!("dyigo-goobj-{}-{}", std::process::id(), pkg.replace('/', "_")));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.s"), src).unwrap();
    std::fs::write(dir.join("go_asm.h"), "").unwrap();
    let st = std::process::Command::new(root.join("pkg/tool/linux_amd64/asm"))
        .args(["-p", pkg, "-I"]).arg(&dir).arg("-I").arg(root.join("pkg/include"))
        .args(["-D", "GOOS_linux", "-D", "GOARCH_amd64", "-o"]).arg(dir.join("a.o")).arg(dir.join("a.s"))
        .status().unwrap();
    assert!(st.success());
    let o = std::fs::read(dir.join("a.o")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    Some(o)
}

pub(crate) const SAMPLE: &str = r#"#include "textflag.h"

DATA tbl<>+0(SB)/8, $0x0102030405060708
DATA tbl<>+8(SB)/8, $0x1112131415161718
GLOBL tbl<>(SB), RODATA|NOPTR, $16

TEXT ·add(SB), NOSPLIT, $0-24
	MOVQ a+0(FP), AX
	ADDQ b+8(FP), AX
	MOVQ AX, ret+16(FP)
	RET

TEXT ·load(SB), NOSPLIT, $0-8
	MOVOU tbl<>(SB), X0
	MOVQ X0, ret+0(FP)
	RET

TEXT ·big(SB), $200-16
	MOVQ n+0(FP), AX
	MOVQ AX, 0(SP)
	CALL ·helper(SB)
	MOVQ 8(SP), AX
	MOVQ AX, ret+8(FP)
	RET

TEXT ·unknown(SB), NOSPLIT, $0
	CALL AX
	RET
"#;

#[test]
fn read_object() {
    let Some(o) = assemble("example.com/x.v2", SAMPLE) else { return };
    let obj = read(&o).unwrap();
    let text: Vec<_> = obj.defs.iter().filter(|d| d.kind == Kind::Text).map(|d| (d.name.as_str(), d.abi, d.args)).collect();
    assert_eq!(
        text,
        [
            ("example.com/x%2ev2.add", ABI0, Some(24)),
            ("example.com/x%2ev2.load", ABI0, Some(8)),
            ("example.com/x%2ev2.big", ABI0, Some(16)),
            ("example.com/x%2ev2.unknown", ABI0, Some(ARGS_SIZE_UNKNOWN))
        ]
    );
    assert_eq!(unescape("example.com/x%2ev2.add"), "example.com/x.v2.add");
    // File-local symbols have no package prefix.
    let tbl = obj.defs.iter().find(|d| d.name == "tbl").unwrap();
    assert!(tbl.local && tbl.kind == Kind::ReadOnly && tbl.data.len() == 16);
    let big = obj.defs.iter().find(|d| d.name.ends_with(".big")).unwrap();
    let kinds: Vec<_> = big.relocs.iter().map(|r| (r.kind, r.target.as_ref().map(|t| t.name.as_str()))).collect();
    assert!(kinds.contains(&(reloc::TLS_LE, None)));
    assert!(kinds.contains(&(reloc::CALL, Some("example.com/x%2ev2.helper"))));
    assert!(kinds.contains(&(reloc::CALL, Some("runtime.morestack_noctxt"))));
    let load = obj.defs.iter().find(|d| d.name.ends_with(".load")).unwrap();
    assert_eq!(load.relocs[0].kind, reloc::PCREL);
    assert_eq!(load.relocs[0].target.as_ref().unwrap().def.map(|i| &obj.defs[i].name), Some(&tbl.name));
}

struct Plain;
impl Names for Plain {
    fn def(&self, d: &Def) -> String {
        let n = unescape(&d.name);
        if d.local { format!("{n}.local") } else { format!("{n}.abi0") }
    }
    fn reference(&self, t: &Target) -> Result<String, String> {
        Ok(format!("{}.abi0", unescape(&t.name)))
    }
    fn tls_g(&self) -> String {
        "rt_tls_g".into()
    }
}

#[test]
fn elf_object() {
    let Some(o) = assemble("example.com/x", SAMPLE) else { return };
    let elf = to_elf(&read(&o).unwrap(), &Plain).unwrap();
    assert_eq!(&elf[..4], b"\x7fELF");
    // With binutils, the symbols and relocations as text.
    let path = std::env::temp_dir().join(format!("dyigo-goobj-{}.o", std::process::id()));
    std::fs::write(&path, &elf).unwrap();
    if let Ok(out) = std::process::Command::new("objdump").arg("-dr").arg(&path).output() {
        let text = String::from_utf8_lossy(&out.stdout);
        if out.status.success() {
            assert!(text.contains("R_X86_64_TPOFF32\trt_tls_g"), "{text}");
            assert!(text.contains("R_X86_64_PLT32\truntime.morestack_noctxt.abi0-0x4"), "{text}");
            assert!(text.contains("R_X86_64_PC32\ttbl.local-0x4"), "{text}");
            assert!(text.contains("<example.com/x.add.abi0>:"), "{text}");
        }
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
#[ignore]
fn dump() {
    let Some(o) = assemble("example.com/x", SAMPLE) else { return };
    for d in read(&o).unwrap().defs {
        eprintln!("{:?} {:?} {} local={} size={} relocs={:?}", d.name, d.kind, d.abi, d.local, d.size, d.relocs.iter().map(|r| (r.kind, r.off, r.add, r.target.as_ref().map(|t| t.name.clone()))).collect::<Vec<_>>());
    }
    let elf = to_elf(&read(&o).unwrap(), &Plain).unwrap();
    std::fs::write("/tmp/claude-1000/s/834172049441/scratchpad/ga/x.elf.o", elf).unwrap();
}

/// Real assembly: every relocation of these files must convert.
#[test]
fn standard_library_files() {
    let Some(root) = oracle() else { return };
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/go/src");
    for (pkg, file) in [
        ("crypto/internal/fips140/sha256", "crypto/internal/fips140/sha256/sha256block_amd64.s"),
        ("crypto/internal/fips140/aes/gcm", "crypto/internal/fips140/aes/gcm/gcm_amd64.s"),
        ("crypto/internal/fips140/nistec", "crypto/internal/fips140/nistec/p256_asm_amd64.s"),
        ("math/big", "math/big/arith_amd64.s"),
        ("crypto/internal/fips140/sha512", "crypto/internal/fips140/sha512/sha512block_amd64.s"),
    ] {
        let dir = std::env::temp_dir().join(format!("dyigo-goobj-std-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("go_asm.h"), "").unwrap();
        let out = std::process::Command::new(root.join("pkg/tool/linux_amd64/asm"))
            .args(["-p", pkg, "-std", "-I"]).arg(&dir).arg("-I").arg(root.join("pkg/include"))
            .args(["-D", "GOOS_linux", "-D", "GOARCH_amd64", "-o"]).arg(dir.join("a.o")).arg(src.join(file))
            .output().unwrap();
        assert!(out.status.success(), "{file}: {}", String::from_utf8_lossy(&out.stderr));
        let obj = read(&std::fs::read(dir.join("a.o")).unwrap()).unwrap();
        assert!(obj.defs.iter().any(|d| d.kind == Kind::Text), "{file}");
        to_elf(&obj, &Plain).unwrap_or_else(|e| panic!("{file}: {e}"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
