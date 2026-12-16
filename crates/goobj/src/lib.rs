//! Go object files of go1.27.4, as gc's assembler writes them, read and written again as ELF relocatable objects for dyigo's
//! linker (design/goasm/02-assembling.md). Oracle: cmd/internal/goobj/objfile.go, cmd/internal/objabi.

mod elf;

pub use elf::{to_elf, Names};

use std::collections::HashMap;

/// The format of go1.27.4's objects.
const MAGIC: &[u8] = b"\x00go120ld";

/// Kinds of symbols (objabi.SymKind).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    ReadOnly,
    /// Data without pointers.
    NoPtrData,
    Data,
    Bss,
    NoPtrBss,
    Other(u8),
}

impl Kind {
    fn of(k: u8) -> Kind {
        match k {
            1 | 2 => Kind::Text,
            3 | 4 => Kind::ReadOnly,
            5 | 6 => Kind::NoPtrData,
            7 | 8 => Kind::Data,
            9 => Kind::Bss,
            10 => Kind::NoPtrBss,
            k => Kind::Other(k),
        }
    }
}

/// Relocations (objabi.RelocType) that objects of the assembler for amd64 contain.
pub mod reloc {
    pub const ADDR: u16 = 1;
    pub const CALL: u16 = 7;
    pub const CALLIND: u16 = 10;
    pub const PCREL: u16 = 14;
    pub const TLS_LE: u16 = 15;
    /// The bit of weak references (R_WEAK).
    pub const WEAK: u16 = 0x8000;
}

/// ABIs of symbols: ABI0, ABIInternal, and that of file-local symbols.
pub const ABI0: u16 = 0;
pub const ABI_INTERNAL: u16 = 1;
pub const ABI_STATIC: u16 = 0xFFFF;

/// A symbol that a relocation refers to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    /// gc's name, the package path escaped as in objabi.PathToPrefix.
    pub name: String,
    pub abi: u16,
    /// The index of a definition in this object, if it is one.
    pub def: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Reloc {
    pub off: u32,
    pub size: u8,
    pub kind: u16,
    pub add: i64,
    pub target: Option<Target>,
}

#[derive(Clone, Debug)]
pub struct Def {
    pub name: String,
    pub abi: u16,
    pub kind: Kind,
    pub dupok: bool,
    pub local: bool,
    pub size: u32,
    pub align: u32,
    pub data: Vec<u8>,
    pub relocs: Vec<Reloc>,
    /// The size of the arguments and results of a function (FuncInfo.Args), if it has one.
    pub args: Option<u32>,
}

#[derive(Debug, Default)]
pub struct Object {
    pub defs: Vec<Def>,
}

/// gc's `FuncInfo.Args` when `TEXT` gives no argument size.
pub const ARGS_SIZE_UNKNOWN: u32 = 0x8000_0000;

const PKG_IDX_NONE: u32 = (1 << 31) - 1;
const PKG_IDX_HASHED64: u32 = PKG_IDX_NONE - 1;
const PKG_IDX_HASHED: u32 = PKG_IDX_NONE - 2;
const PKG_IDX_BUILTIN: u32 = PKG_IDX_NONE - 3;
const PKG_IDX_SELF: u32 = PKG_IDX_NONE - 4;

const SYM_SIZE: u32 = 8 + 2 + 1 + 1 + 1 + 4 + 4;
const RELOC_SIZE: u32 = 4 + 1 + 2 + 8 + 8;
const AUX_SIZE: u32 = 1 + 8;
const REF_NAME_SIZE: u32 = 8 + 8;
const AUX_FUNC_INFO: u8 = 1;

// Blocks of the file, in order (goobj.Blk*).
const BLK_SYMDEF: usize = 3;
const BLK_HASHED64DEF: usize = 4;
const BLK_HASHEDDEF: usize = 5;
const BLK_NONPKGDEF: usize = 6;
const BLK_NONPKGREF: usize = 7;
const BLK_RELOC_IDX: usize = 11;
const BLK_AUX_IDX: usize = 12;
const BLK_DATA_IDX: usize = 13;
const BLK_RELOC: usize = 14;
const BLK_AUX: usize = 15;
const BLK_DATA: usize = 16;
const BLK_REF_NAME: usize = 17;
const NBLK: usize = 19;

/// The names of the builtin symbols of goobj, by index.
fn builtins() -> &'static [String] {
    static LIST: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        include_str!("../../../reference/go/src/cmd/internal/goobj/builtinlist.go")
            .lines()
            .filter_map(|l| l.trim().strip_prefix("{\"")?.split('"').next().map(String::from))
            .collect()
    })
}

struct Reader<'a> {
    b: &'a [u8],
    off: [u32; NBLK],
}

impl<'a> Reader<'a> {
    fn u8(&self, o: u32) -> Result<u8, String> {
        self.b.get(o as usize).copied().ok_or_else(|| format!("object truncated at {o}"))
    }
    fn bytes(&self, o: u32, n: u32) -> Result<&'a [u8], String> {
        self.b.get(o as usize..(o as usize).checked_add(n as usize).ok_or("overflow")?).ok_or_else(|| format!("object truncated at {o}"))
    }
    fn u16(&self, o: u32) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.bytes(o, 2)?.try_into().unwrap()))
    }
    fn u32(&self, o: u32) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.bytes(o, 4)?.try_into().unwrap()))
    }
    fn u64(&self, o: u32) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.bytes(o, 8)?.try_into().unwrap()))
    }
    /// A string: length and offset.
    fn string(&self, o: u32) -> Result<String, String> {
        let (n, at) = (self.u32(o)?, self.u32(o + 4)?);
        Ok(String::from_utf8_lossy(self.bytes(at, n)?).into_owned())
    }
    fn count(&self, blk: usize, size: u32) -> u32 {
        (self.off[blk + 1] - self.off[blk]) / size
    }
}

/// Reads an object that gc's assembler wrote (with or without its header line "go object ...\n!\n").
pub fn read(file: &[u8]) -> Result<Object, String> {
    let start = if file.starts_with(b"go object ") {
        let i = file.windows(3).position(|w| w == b"\n!\n").ok_or("no end of the header of the Go object")?;
        i + 3
    } else {
        0
    };
    let b = &file[start..];
    if !b.starts_with(MAGIC) {
        return Err("not a Go object of go1.27.4 (wrong magic)".into());
    }
    let mut r = Reader { b, off: [0; NBLK] };
    let mut at = (MAGIC.len() + 8 + 4) as u32;
    for i in 0..NBLK {
        r.off[i] = r.u32(at)?;
        at += 4;
    }
    // Definitions: of the package, hashed (short and long), then not of a package; relocations, aux and data are indexed in this order.
    let blocks = [(BLK_SYMDEF, PKG_IDX_SELF), (BLK_HASHED64DEF, PKG_IDX_HASHED64), (BLK_HASHEDDEF, PKG_IDX_HASHED), (BLK_NONPKGDEF, PKG_IDX_NONE)];
    let mut defs: Vec<Def> = vec![];
    let mut index: HashMap<(u32, u32), usize> = HashMap::new();
    let sym = |r: &Reader, o: u32| -> Result<(String, u16, u8, u8, u32, u32), String> {
        Ok((r.string(o)?, r.u16(o + 8)?, r.u8(o + 10)?, r.u8(o + 11)?, r.u32(o + 13)?, r.u32(o + 17)?))
    };
    for (blk, pkg) in blocks {
        for i in 0..r.count(blk, SYM_SIZE) {
            let (name, abi, kind, flag, size, align) = sym(&r, r.off[blk] + i * SYM_SIZE)?;
            index.insert((pkg, i), defs.len());
            defs.push(Def {
                name,
                abi,
                kind: Kind::of(kind),
                dupok: flag & 1 != 0,
                local: flag & 2 != 0 || abi == ABI_STATIC,
                size,
                align,
                data: vec![],
                relocs: vec![],
                args: None,
            });
        }
    }
    let nonpkg_defs = r.count(BLK_NONPKGDEF, SYM_SIZE);
    let mut nonpkg_refs = vec![];
    for i in 0..r.count(BLK_NONPKGREF, SYM_SIZE) {
        let (name, abi, ..) = sym(&r, r.off[BLK_NONPKGREF] + i * SYM_SIZE)?;
        nonpkg_refs.push((name, abi));
    }
    let mut ref_names: HashMap<(u32, u32), String> = HashMap::new();
    for i in 0..r.count(BLK_REF_NAME, REF_NAME_SIZE) {
        let o = r.off[BLK_REF_NAME] + i * REF_NAME_SIZE;
        ref_names.insert((r.u32(o)?, r.u32(o + 4)?), r.string(o + 8)?);
    }
    let resolve = |pkg: u32, idx: u32, defs: &[Def]| -> Result<Option<Target>, String> {
        if pkg == 0 && idx == 0 {
            return Ok(None);
        }
        if let Some(&d) = index.get(&(pkg, idx)) {
            return Ok(Some(Target { name: defs[d].name.clone(), abi: defs[d].abi, def: Some(d) }));
        }
        let (name, abi) = match pkg {
            PKG_IDX_NONE => {
                let (n, a) = nonpkg_refs.get((idx - nonpkg_defs) as usize).ok_or(format!("bad reference to symbol {idx} of no package"))?;
                (n.clone(), *a)
            }
            PKG_IDX_BUILTIN => (builtins().get(idx as usize).ok_or(format!("bad builtin symbol {idx}"))?.clone(), ABI0),
            _ => (ref_names.get(&(pkg, idx)).ok_or(format!("no name for symbol {idx} of package {pkg}"))?.clone(), ABI0),
        };
        Ok(Some(Target { name, abi, def: None }))
    };
    let total = defs.len() as u32;
    for i in 0..total {
        let d = &mut defs[i as usize];
        // Data.
        let (a, e) = (r.u32(r.off[BLK_DATA_IDX] + i * 4)?, r.u32(r.off[BLK_DATA_IDX] + i * 4 + 4)?);
        d.data = r.bytes(r.off[BLK_DATA] + a, e - a)?.to_vec();
    }
    for i in 0..total {
        let (a, e) = (r.u32(r.off[BLK_RELOC_IDX] + i * 4)?, r.u32(r.off[BLK_RELOC_IDX] + i * 4 + 4)?);
        let mut relocs = vec![];
        for j in a..e {
            let o = r.off[BLK_RELOC] + j * RELOC_SIZE;
            let target = resolve(r.u32(o + 15)?, r.u32(o + 19)?, &defs)?;
            relocs.push(Reloc { off: r.u32(o)?, size: r.u8(o + 4)?, kind: r.u16(o + 5)?, add: r.u64(o + 7)? as i64, target });
        }
        // FuncInfo: its data starts with Args.
        let (a, e) = (r.u32(r.off[BLK_AUX_IDX] + i * 4)?, r.u32(r.off[BLK_AUX_IDX] + i * 4 + 4)?);
        let mut args = None;
        for j in a..e {
            let o = r.off[BLK_AUX] + j * AUX_SIZE;
            if r.u8(o)? == AUX_FUNC_INFO {
                if let Some(Target { def: Some(f), .. }) = resolve(r.u32(o + 1)?, r.u32(o + 5)?, &defs)? {
                    args = defs[f].data.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
                }
            }
        }
        defs[i as usize].relocs = relocs;
        defs[i as usize].args = args;
    }
    Ok(Object { defs })
}

/// objabi.PathToPrefix undone: "%xx" escapes in the package path of a symbol name.
pub fn unescape(name: &str) -> String {
    let b = name.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests;
