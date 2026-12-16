//! ELF64 relocatable objects for x86-64 from Go objects: one section per symbol, symbols, relocations (design/goasm/02).

use super::*;

/// How symbols are named in the ELF object.
pub trait Names {
    /// The name of a defined symbol.
    fn def(&self, d: &Def) -> String;
    /// The name of a symbol referenced and not defined here, or why it cannot be.
    fn reference(&self, t: &Target) -> Result<String, String>;
    /// The thread-local variable that holds `g` (R_TLS_LE without symbol).
    fn tls_g(&self) -> String;
}

const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const SHT_NOBITS: u32 = 8;
const SHF_WRITE: u64 = 1;
const SHF_ALLOC: u64 = 2;
const SHF_EXECINSTR: u64 = 4;
const SHF_INFO_LINK: u64 = 0x40;
const STB_LOCAL: u8 = 0;
const STB_GLOBAL: u8 = 1;
const STB_WEAK: u8 = 2;
const STT_NOTYPE: u8 = 0;
const STT_OBJECT: u8 = 1;
const STT_FUNC: u8 = 2;
const STT_TLS: u8 = 6;
const R_X86_64_64: u32 = 1;
const R_X86_64_PC32: u32 = 2;
const R_X86_64_32: u32 = 10;
const R_X86_64_TPOFF32: u32 = 23;
const R_X86_64_PLT32: u32 = 4;

struct Section {
    name: String,
    kind: u32,
    flags: u64,
    align: u64,
    data: Vec<u8>,
    size: u64,
    link: u32,
    info: u32,
    entsize: u64,
}

struct Symbol {
    name: String,
    info: u8,
    shndx: u16,
    value: u64,
    size: u64,
}

#[derive(Default)]
struct Strings {
    data: Vec<u8>,
    at: HashMap<String, u32>,
}
impl Strings {
    fn new() -> Strings {
        Strings { data: vec![0], at: HashMap::new() }
    }
    fn add(&mut self, s: &str) -> u32 {
        if s.is_empty() {
            return 0;
        }
        if let Some(&o) = self.at.get(s) {
            return o;
        }
        let o = self.data.len() as u32;
        self.data.extend_from_slice(s.as_bytes());
        self.data.push(0);
        self.at.insert(s.to_string(), o);
        o
    }
}

/// Alignment of data as gc's linker gives it: the largest power of two not above the size, at most 32.
fn data_align(size: u32, align: u32) -> u64 {
    if align > 0 {
        return align as u64;
    }
    let mut a = 1u64;
    while a * 2 <= size as u64 && a < 32 {
        a *= 2;
    }
    a
}

/// The ELF object for `obj`. Symbols other than code and data (FUNCDATA, pc tables, DWARF of gc) are left out.
pub fn to_elf(obj: &Object, names: &dyn Names) -> Result<Vec<u8>, String> {
    let mut sections: Vec<Section> = vec![Section { name: String::new(), kind: 0, flags: 0, align: 0, data: vec![], size: 0, link: 0, info: 0, entsize: 0 }];
    // The section of each kept definition.
    let mut section_of: HashMap<usize, u16> = HashMap::new();
    for (i, d) in obj.defs.iter().enumerate() {
        // Auxiliary symbols of gc (FuncInfo, pc tables) have no name and are only reached through aux references.
        if d.name.is_empty() {
            continue;
        }
        let name = names.def(d);
        let (prefix, kind, flags, align) = match d.kind {
            Kind::Text => (".text", SHT_PROGBITS, SHF_ALLOC | SHF_EXECINSTR, (d.align.max(32)) as u64),
            Kind::ReadOnly => (".rodata", SHT_PROGBITS, SHF_ALLOC, data_align(d.size, d.align)),
            Kind::NoPtrData | Kind::Data => (".data", SHT_PROGBITS, SHF_ALLOC | SHF_WRITE, data_align(d.size, d.align)),
            Kind::Bss | Kind::NoPtrBss => (".bss", SHT_NOBITS, SHF_ALLOC | SHF_WRITE, data_align(d.size, d.align)),
            Kind::Other(_) => continue,
        };
        // Data shorter than the symbol is padded with zeros (DATA of part of a GLOBL).
        let mut data = if kind == SHT_NOBITS { vec![] } else { d.data.clone() };
        if kind != SHT_NOBITS && data.len() < d.size as usize {
            data.resize(d.size as usize, 0);
        }
        section_of.insert(i, sections.len() as u16);
        sections.push(Section { name: format!("{prefix}.{name}"), kind, flags, align, data, size: d.size as u64, link: 0, info: 0, entsize: 0 });
    }
    // Symbols: local ones first.
    let mut symbols = vec![Symbol { name: String::new(), info: 0, shndx: 0, value: 0, size: 0 }];
    let mut symbol_of_def: HashMap<usize, u32> = HashMap::new();
    for pass in [true, false] {
        for (i, d) in obj.defs.iter().enumerate() {
            let Some(&shndx) = section_of.get(&i) else { continue };
            if d.local != pass {
                continue;
            }
            let typ = if d.kind == Kind::Text { STT_FUNC } else { STT_OBJECT };
            let bind = if d.local { STB_LOCAL } else if d.dupok { STB_WEAK } else { STB_GLOBAL };
            symbol_of_def.insert(i, symbols.len() as u32);
            symbols.push(Symbol { name: names.def(d), info: bind << 4 | typ, shndx, value: 0, size: d.size as u64 });
        }
    }
    let first_global = symbols.iter().position(|s| s.info >> 4 != STB_LOCAL && !s.name.is_empty()).unwrap_or(symbols.len()) as u32;
    let mut undefined: HashMap<String, u32> = HashMap::new();
    let mut external = |name: String, info: u8, symbols: &mut Vec<Symbol>| -> u32 {
        *undefined.entry(name.clone()).or_insert_with(|| {
            symbols.push(Symbol { name, info, shndx: 0, value: 0, size: 0 });
            symbols.len() as u32 - 1
        })
    };
    // Relocations, per section.
    let mut relas: Vec<(u16, Vec<u8>)> = vec![];
    for (i, d) in obj.defs.iter().enumerate() {
        let Some(&shndx) = section_of.get(&i) else { continue };
        let mut rela = vec![];
        for r in &d.relocs {
            let kind = r.kind & !reloc::WEAK;
            let (typ, addend) = match (kind, r.size) {
                (reloc::CALLIND, _) => continue,
                (reloc::CALL, 4) => (R_X86_64_PLT32, r.add - 4),
                (reloc::PCREL, 4) => (R_X86_64_PC32, r.add - 4),
                (reloc::ADDR, 8) => (R_X86_64_64, r.add),
                (reloc::ADDR, 4) => (R_X86_64_32, r.add),
                (reloc::TLS_LE, 4) => (R_X86_64_TPOFF32, r.add),
                _ => return Err(format!("{}: relocation of type {} and size {} is not supported", d.name, r.kind, r.size)),
            };
            let sym = match (&r.target, kind) {
                (None, reloc::TLS_LE) => external(names.tls_g(), STB_GLOBAL << 4 | STT_TLS, &mut symbols),
                (None, _) => return Err(format!("{}: relocation of type {} without symbol", d.name, r.kind)),
                (Some(Target { def: Some(t), .. }), _) if symbol_of_def.contains_key(t) => symbol_of_def[t],
                (Some(Target { def: Some(_), name, .. }), _) => return Err(format!("{}: reference to {name:?}, which is not code or data", d.name)),
                (Some(t), _) => {
                    let name = names.reference(t).map_err(|e| format!("{}: {e}", d.name))?;
                    external(name, STB_GLOBAL << 4 | STT_NOTYPE, &mut symbols)
                }
            };
            rela.extend_from_slice(&(r.off as u64).to_le_bytes());
            rela.extend_from_slice(&((sym as u64) << 32 | typ as u64).to_le_bytes());
            rela.extend_from_slice(&addend.to_le_bytes());
        }
        if !rela.is_empty() {
            relas.push((shndx, rela));
        }
    }
    // A defined local symbol may only come before the first global one; names of undefined symbols are global.
    let symtab_index = (sections.len() + relas.len()) as u32;
    for (shndx, rela) in relas {
        let name = format!(".rela{}", sections[shndx as usize].name);
        let size = rela.len() as u64;
        sections.push(Section { name, kind: SHT_RELA, flags: SHF_INFO_LINK, align: 8, data: rela, size, link: symtab_index, info: shndx as u32, entsize: 24 });
    }
    let mut strtab = Strings::new();
    let mut symtab = vec![];
    for s in &symbols {
        let n = strtab.add(&s.name);
        symtab.extend_from_slice(&n.to_le_bytes());
        symtab.push(s.info);
        symtab.push(0);
        symtab.extend_from_slice(&s.shndx.to_le_bytes());
        symtab.extend_from_slice(&s.value.to_le_bytes());
        symtab.extend_from_slice(&s.size.to_le_bytes());
    }
    let n = sections.len() as u32;
    let ss = symtab.len() as u64;
    sections.push(Section { name: ".symtab".into(), kind: SHT_SYMTAB, flags: 0, align: 8, data: symtab, size: ss, link: n + 1, info: first_global, entsize: 24 });
    let sz = strtab.data.len() as u64;
    sections.push(Section { name: ".strtab".into(), kind: SHT_STRTAB, flags: 0, align: 1, data: strtab.data, size: sz, link: 0, info: 0, entsize: 0 });
    sections.push(Section { name: ".note.GNU-stack".into(), kind: SHT_PROGBITS, flags: 0, align: 1, data: vec![], size: 0, link: 0, info: 0, entsize: 0 });
    let mut shstr = Strings::new();
    let names_at: Vec<u32> = sections.iter().map(|s| shstr.add(&s.name)).collect();
    let shstrndx = sections.len() as u16;
    let shstr_name = shstr.add(".shstrtab");
    let sz = shstr.data.len() as u64;
    sections.push(Section { name: ".shstrtab".into(), kind: SHT_STRTAB, flags: 0, align: 1, data: shstr.data, size: sz, link: 0, info: 0, entsize: 0 });
    // Layout: header, section contents, section headers.
    let mut out = vec![0u8; 64];
    let mut offsets = vec![];
    for s in &sections {
        let align = s.align.max(1) as usize;
        while out.len() % align != 0 {
            out.push(0);
        }
        offsets.push(out.len() as u64);
        out.extend_from_slice(&s.data);
    }
    while out.len() % 8 != 0 {
        out.push(0);
    }
    let shoff = out.len() as u64;
    for (i, s) in sections.iter().enumerate() {
        let name = if i == sections.len() - 1 { shstr_name } else { names_at[i] };
        out.extend_from_slice(&name.to_le_bytes());
        out.extend_from_slice(&s.kind.to_le_bytes());
        out.extend_from_slice(&s.flags.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&(if i == 0 { 0 } else { offsets[i] }).to_le_bytes());
        out.extend_from_slice(&s.size.to_le_bytes());
        out.extend_from_slice(&s.link.to_le_bytes());
        out.extend_from_slice(&s.info.to_le_bytes());
        out.extend_from_slice(&s.align.to_le_bytes());
        out.extend_from_slice(&s.entsize.to_le_bytes());
    }
    let header = &mut out[..64];
    header[..4].copy_from_slice(b"\x7fELF");
    header[4] = 2; // 64 bits
    header[5] = 1; // little-endian
    header[6] = 1; // version
    header[16..18].copy_from_slice(&1u16.to_le_bytes()); // relocatable
    header[18..20].copy_from_slice(&62u16.to_le_bytes()); // x86-64
    header[20..24].copy_from_slice(&1u32.to_le_bytes());
    header[40..48].copy_from_slice(&shoff.to_le_bytes());
    header[52..54].copy_from_slice(&64u16.to_le_bytes());
    header[58..60].copy_from_slice(&64u16.to_le_bytes());
    header[60..62].copy_from_slice(&(sections.len() as u16).to_le_bytes());
    header[62..64].copy_from_slice(&shstrndx.to_le_bytes());
    Ok(out)
}
