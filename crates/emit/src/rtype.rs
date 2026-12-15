//! Type descriptors with the layouts of internal/abi, and itabs.
//! Oracle: cmd/compile/internal/reflectdata.
//!
//! Programs are linked at fixed addresses below 2 GiB, so the 32-bit offsets
//! of names, types and code in descriptors are simply their addresses.

use crate::Emit;
use dyigo_tir::types::{unqualified, ChanDir};
use dyigo_tir::*;

const UNCOMMON: u8 = 1;
const NAMED: u8 = 1 << 2;
const REGULAR_MEMORY: u8 = 1 << 3;
const GC_MASK_ON_DEMAND: u8 = 1 << 4;
const DIRECT_IFACE: u8 = 1 << 5;
/// Larger pointer bitmaps are built at run time.
pub(crate) const MAX_MASK_WORDS: u64 = 1 << 14;

fn off(sym: &str) -> String {
    if sym == "null" { "i32 0".into() } else { format!("i32 trunc (i64 ptrtoint (ptr {sym} to i64) to i32)") }
}
fn varint(mut n: usize, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}
fn is_exported(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}
/// The name of a named type without package and type arguments.
fn base_name(name: &str) -> &str {
    let name = name.split('[').next().unwrap();
    name.rsplit('.').next().unwrap()
}
/// The package path of a qualified name.
fn package(name: &str) -> Option<&str> {
    name.rsplit_once('.').map(|p| p.0)
}

impl Emit {
    /// The symbol of the descriptor of `t`, queueing its emission.
    pub(crate) fn rtype(&mut self, t: Ty) -> String {
        if let Some(s) = self.rtypes.get(&t) {
            return s.clone();
        }
        let name = format!("@type.{}", self.type_id(t));
        self.rtypes.insert(t, name.clone());
        self.rtype_queue.push(t);
        name
    }

    /// The part of symbols that stands for a type: a hash of its structure, since
    /// numbers differ between programs and would make cached objects useless.
    pub(crate) fn type_id(&mut self, t: Ty) -> String {
        if let Some(s) = self.type_ids.get(&t) {
            return s.clone();
        }
        let mut key = String::new();
        self.type_key(t, &mut key);
        let hash = crate::hash128(key.as_bytes());
        // Local types of one package can have the same name.
        let n = self.type_names.entry(hash).or_default();
        *n += 1;
        let id = if *n == 1 { format!("{hash:032x}") } else { format!("{hash:032x}.{n}") };
        self.type_ids.insert(t, id.clone());
        id
    }
    fn type_key(&self, t: Ty, out: &mut String) {
        let types = &self.p.types;
        let mut list = |prefix: String, parts: &[Ty]| {
            *out += &prefix;
            for p in parts {
                self.type_key(*p, out);
                out.push(';');
            }
        };
        match types.kind(t) {
            Kind::Named(_) => {
                list(types.link_name(t), &[]);
            }
            Kind::Pointer(e) => list("*".into(), &[*e]),
            Kind::Slice(e) => list("[]".into(), &[*e]),
            Kind::Array(n, e) => list(format!("[{n}]"), &[*e]),
            Kind::Map(k, v) => list("map".into(), &[*k, *v]),
            Kind::Chan(d, e) => list(format!("chan {d:?}"), &[*e]),
            Kind::Func(s) => {
                list(format!("func{}{}", s.params.len(), s.variadic), &s.params);
                list(String::new(), &s.results);
            }
            Kind::Struct(f) => f.iter().for_each(|f| list(format!("field {} {} {:?} ", f.name, f.embedded, f.tag), &[f.ty])),
            Kind::Interface(m) => m.iter().for_each(|(n, t)| list(format!("method {n} "), &[*t])),
            k => list(format!("{k:?}"), &[]),
        }
    }

    pub(crate) fn flush_rtypes(&mut self) {
        let mut texts = vec![];
        // Write barriers in the wrappers can need further descriptors.
        while !self.rtype_queue.is_empty() {
            while let Some(t) = self.rtype_queue.pop() {
                texts.push((t, self.emit_rtype(t)));
            }
            self.call_wrappers();
        }
        for (t, text) in &texts {
            // Only now is it known which pointer types exist.
            let p = self.p.types.ptr(*t);
            let p = self.rtypes.get(&p).map_or("null", |s| s);
            let text = text.replace("@PTRTOTHIS@", &off(p));
            let sym = self.rtypes[t].clone();
            self.define(&sym, "constant ", &text);
        }
        // Unnamed types by string, for reflect.
        let mut links: Vec<_> = texts
            .iter()
            .map(|t| t.0)
            .filter(|t| !matches!(self.p.types.kind(*t), Kind::Named(_) | Kind::Basic(_) | Kind::Interface(_)))
            .map(|t| (self.p.types.name(t), t))
            .collect();
        links.sort();
        let list: Vec<_> = links.iter().map(|l| format!("ptr {}", self.rtypes[&l.1])).collect();
        self.define("@go.typelinks", "constant ", &format!("[{} x ptr] [{}]", list.len(), list.join(", ")));
        self.ntypelinks = list.len();
    }

    /// abi.Name: flags, length, text, optional tag and package path.
    fn abi_name(&mut self, name: &str, tag: &str, embedded: bool, pkg: Option<&str>) -> String {
        self.abi_bytes(name, is_exported(name), tag, embedded, pkg)
    }
    fn pkg_path(&mut self, path: &str) -> String {
        if path.is_empty() { "null".into() } else { self.abi_bytes(path, false, "", false, None) }
    }
    fn abi_bytes(&mut self, name: &str, exported: bool, tag: &str, embedded: bool, pkg: Option<&str>) -> String {
        let mut b = vec![exported as u8 | (!tag.is_empty() as u8) << 1 | (pkg.is_some() as u8) << 2 | (embedded as u8) << 3];
        varint(name.len(), &mut b);
        b.extend(name.bytes());
        if !tag.is_empty() {
            varint(tag.len(), &mut b);
            b.extend(tag.bytes());
        }
        let Some(pkg) = pkg else { return self.bytes(&b) };
        let p = self.pkg_path(pkg);
        let key = format!("name:{b:?}{pkg}").into_bytes();
        if let Some(s) = self.strings.get(&key) {
            return s.clone();
        }
        let sym = self.fresh("name");
        let n = b.len();
        let text = crate::escape(&b);
        self.define(&sym, "constant ", &format!("<{{[{n} x i8], i32}}> <{{[{n} x i8] c\"{text}\", {}}}>", off(&p)));
        self.strings.insert(key, sym.clone());
        sym
    }

    /// Marks the pointer words of a value of type `t` at word `at`.
    pub(crate) fn pointer_words(&self, t: Ty, at: u64, out: &mut Vec<u64>) {
        let types = &self.p.types;
        match types.ukind(t) {
            Kind::Basic(Basic::String | Basic::UnsafePointer) | Kind::Slice(_) => out.push(at),
            Kind::Basic(_) => {}
            // Types and itabs are not collected, or kept alive otherwise by package reflect (fillptrmask).
            Kind::Interface(_) => out.push(at + 1),
            Kind::Array(n, e) if types.has_pointers(*e) => {
                let w = types.size_align(*e).0 / 8;
                (0..*n as u64).for_each(|i| self.pointer_words(*e, at + i * w, out));
            }
            Kind::Array(..) => {}
            Kind::Struct(f) => {
                for (f, o) in f.iter().zip(types.struct_layout(t).0) {
                    if types.has_pointers(f.ty) {
                        self.pointer_words(f.ty, at + o / 8, out);
                    }
                }
            }
            _ if !types.has_pointers(t) => {}
            _ => out.push(at),
        }
    }
    /// Size of the prefix of a value that can contain pointers.
    pub(crate) fn ptr_bytes(&self, t: Ty) -> u64 {
        let types = &self.p.types;
        if !types.has_pointers(t) {
            return 0;
        }
        match types.ukind(t) {
            Kind::Interface(_) => 16,
            Kind::Array(n, e) => (*n as u64 - 1) * types.size_align(*e).0 + self.ptr_bytes(*e),
            Kind::Struct(f) => {
                let i = f.iter().rposition(|f| types.has_pointers(f.ty)).unwrap();
                types.struct_layout(t).0[i] + self.ptr_bytes(f[i].ty)
            }
            _ => 8,
        }
    }
    /// Values can be compared and hashed as plain bytes.
    pub(crate) fn regular_memory(&self, t: Ty) -> bool {
        let types = &self.p.types;
        match types.ukind(t) {
            Kind::Basic(b) => b.int_info().is_some() || matches!(b, Basic::Bool | Basic::UnsafePointer),
            Kind::Pointer(_) | Kind::Chan(..) => true,
            Kind::Array(_, e) => self.regular_memory(*e),
            Kind::Struct(f) => {
                let sum: u64 = f.iter().map(|f| types.size_align(f.ty).0).sum();
                sum == types.size_align(t).0 && f.iter().all(|f| unqualified(&f.name) != "_" && self.regular_memory(f.ty))
            }
            _ => false,
        }
    }

    /// Type and initialiser of the descriptor.
    fn emit_rtype(&mut self, t: Ty) -> String {
        let types = &self.p.types;
        let (size, align) = types.size_align(t);
        let name = types.name(t);
        let under = types.ukind(t).clone();
        let named = types.as_named(t).cloned();
        let direct = types.is_direct(t);
        let comparable = types.comparable(t);
        // Oracle: typePkg. Names carry a package only if it is another one.
        let pkg = match types.kind(t) {
            Kind::Array(_, e) | Kind::Slice(e) | Kind::Pointer(e) | Kind::Chan(_, e) => types.as_named(*e),
            _ => named.as_ref(),
        };
        let pkg = match types.kind(t) {
            Kind::Basic(Basic::UnsafePointer) => "unsafe".to_string(),
            _ => pkg.map_or(String::new(), |n| n.pkg.clone()),
        };
        let pointer = self.p.types.ptr(t);
        if named.is_some() || self.p.methods.contains_key(&pointer) {
            self.rtype(pointer); // reflect finds it through PtrToThis
        }

        // The part specific to the kind.
        let mut tys: Vec<&str> = vec![];
        let mut vals: Vec<String> = vec![];
        macro_rules! field {
            ($t:literal, $v:expr) => {{
                let v = $v;
                tys.push($t);
                vals.push(format!("{} {v}", $t));
            }};
        }
        let mut in_out = vec![];
        let kind = match &under {
            Kind::Basic(Basic::String) => 24,
            Kind::Basic(Basic::UnsafePointer) => 26,
            Kind::Basic(b) => *b as u32 + 1,
            Kind::Array(n, e) => {
                let s = self.p.types.slice(*e);
                field!("ptr", self.rtype(*e));
                field!("ptr", self.rtype(s));
                field!("i64", n);
                17
            }
            Kind::Chan(d, e) => {
                field!("ptr", self.rtype(*e));
                field!("i64", match d { ChanDir::Recv => 1, ChanDir::Send => 2, ChanDir::Both => 3 });
                18
            }
            Kind::Func(s) => {
                field!("i16", s.params.len());
                field!("i16", s.results.len() as i64 - if s.variadic { 1 << 15 } else { 0 });
                // Padding in the oracle. For finalizers, see overlay/runtime/mfinal_dyigo.go.
                field!("i32", self.outs(&s.results).into_iter().filter(|o| *o).count());
                in_out = s.params.iter().chain(&s.results).copied().collect();
                19
            }
            Kind::Interface(m) => {
                field!("ptr", self.pkg_path(&pkg));
                let mut list = vec![];
                for (n, sig) in m {
                    let nm = self.abi_name(unqualified(n), "", false, package(n).filter(|p| *p != pkg));
                    let sig = self.rtype(*sig);
                    list.push(format!("{{i32, i32}} {{{}, {}}}", off(&nm), off(&sig)));
                }
                field!("ptr", self.table("imethods", "{i32, i32}", &list));
                field!("i64", m.len());
                field!("i64", m.len());
                20
            }
            Kind::Map(k, v) => {
                self.map_type(*k, *v, &mut tys, &mut vals);
                21
            }
            Kind::Pointer(e) => {
                field!("ptr", self.rtype(*e));
                22
            }
            Kind::Slice(e) => {
                field!("ptr", self.rtype(*e));
                23
            }
            Kind::Struct(f) => {
                let path = f.iter().find_map(|f| package(&f.name)).unwrap_or("").to_string();
                field!("ptr", self.pkg_path(&path));
                let offs = self.p.types.struct_layout(t).0;
                let mut list = vec![];
                for (f, o) in f.iter().zip(offs) {
                    let n = self.abi_name(unqualified(&f.name), &f.tag, f.embedded, None);
                    let ft = self.rtype(f.ty);
                    list.push(format!("{{ptr, ptr, i64}} {{ptr {n}, ptr {ft}, i64 {o}}}"));
                }
                field!("ptr", self.table("fields", "{ptr, ptr, i64}", &list));
                field!("i64", f.len());
                field!("i64", f.len());
                25
            }
            Kind::Invalid | Kind::Named(_) => unreachable!("descriptor for {name}"),
        };

        let methods = if matches!(under, Kind::Interface(_)) { vec![] } else { self.p.methods.get(&t).cloned().unwrap_or_default() };
        let mut flags = 0;
        if named.is_some() || pkg == "unsafe" || !methods.is_empty() {
            flags |= UNCOMMON;
            let path = self.pkg_path(&pkg);
            // The method table follows the uncommon part and, for functions,
            // the parameter types.
            let exported = methods.iter().filter(|m| package(&m.name).is_none()).count();
            let moff = 16 + 8 * in_out.len();
            tys.extend(["i32", "i16", "i16", "i32", "i32"]);
            vals.extend([off(&path), format!("i16 {}", methods.len()), format!("i16 {exported}"), format!("i32 {moff}"), "i32 0".into()]);
        }
        for p in in_out {
            field!("ptr", self.rtype(p));
        }
        for m in &methods {
            let n = self.abi_name(unqualified(&m.name), "", false, package(&m.name).filter(|p| *p != pkg));
            tys.extend(["i32"; 4]);
            vals.push(off(&n));
            // Methods that cannot be called are not compiled.
            match m.func {
                Some(f) => {
                    let (sig, f) = (self.rtype(m.sig), self.symbol(f));
                    let tfn = m.direct.map_or(f.clone(), |d| self.symbol(d));
                    vals.extend([off(&sig), off(&f), off(&tfn)]);
                }
                None => vals.extend(["i32 0".to_string(), "i32 0".into(), "i32 0".into()]),
            }
        }

        if named.is_some() || matches!(self.p.types.kind(t), Kind::Basic(_)) {
            flags |= NAMED;
        }
        if direct {
            flags |= DIRECT_IFACE;
        }
        if self.regular_memory(t) {
            flags |= REGULAR_MEMORY;
        }
        let ptr_bytes = self.ptr_bytes(t);
        let mask = if ptr_bytes == 0 {
            "null".to_string()
        } else if ptr_bytes / 8 > MAX_MASK_WORDS {
            flags |= GC_MASK_ON_DEMAND;
            let s = self.fresh("gcmask");
            self.define(&s, "global ", "ptr null");
            s
        } else {
            let mut words = vec![];
            self.pointer_words(t, 0, &mut words);
            let mut bits = vec![0u8; (ptr_bytes as usize / 8).div_ceil(64) * 8];
            words.iter().for_each(|w| bits[*w as usize / 8] |= 1 << (w % 8));
            self.bytes(&bits)
        };
        let equal = if comparable {
            let own = self.equal_func(t);
            let t = self.rtypes[&t].clone();
            let e = t.replacen("type", "eq", 1);
            match own {
                Some(f) => self.define(&e, "constant ", &format!("ptr {f}")),
                None => self.define(&e, "constant ", &format!("{{ptr, ptr}} {{ptr @rt_type_equal, ptr {t}}}")),
            }
            e
        } else {
            "null".into()
        };
        let hash = self.type_hash(t);
        let sym = match self.p.types.kind(t) {
            Kind::Pointer(e) => self.p.types.as_named(*e),
            _ => named.as_ref(),
        };
        let exported = sym.is_some_and(|n| is_exported(base_name(&n.name)));
        let str = self.abi_bytes(&name, exported, "", false, None);
        format!(
            "{{i64, i64, i32, i8, i8, i8, i8, ptr, ptr, i32, i32{}}} {{i64 {size}, i64 {ptr_bytes}, i32 {}, i8 {flags}, i8 {align}, i8 {align}, \
             i8 {kind}, ptr {equal}, ptr {mask}, {}, @PTRTOTHIS@{}}}",
            tys.iter().map(|t| format!(", {t}")).collect::<String>(),
            hash,
            off(&str),
            vals.iter().map(|v| format!(", {v}")).collect::<String>(),
        )
    }

    /// FNV-1a over the name that identifies the type.
    pub(crate) fn type_hash(&self, t: Ty) -> i32 {
        let id = self.p.types.link_name(t);
        id.bytes().fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x01000193)) as i32
    }

    /// The hash function for keys of type `t`, which agrees with runtime.typehash.
    fn hasher(&mut self, t: Ty) -> String {
        let types = &self.p.types;
        let special = match types.ukind(t) {
            Kind::Basic(Basic::String) => Some("strhash"),
            Kind::Interface(m) => Some(if m.is_empty() { "nilinterhash" } else { "interhash" }),
            _ if self.regular_memory(t) => match types.size_align(t).0 {
                4 => Some("memhash32"),
                8 => Some("memhash64"),
                _ => None,
            },
            _ => None,
        };
        if let Some(f) = special {
            let sym = format!("@hash.{f}");
            if !self.defined.contains(&sym) {
                self.define(&sym, "constant ", &format!("ptr @\"runtime.{f}\""));
            }
            return sym;
        }
        if let Some(f) = self.hash_func(t) {
            let sym = f.replacen("type.hash", "hash.of", 1);
            if !self.defined.contains(&sym) {
                self.define(&sym, "constant ", &format!("ptr {f}"));
            }
            return sym;
        }
        let t = self.rtype(t);
        let sym = t.replacen("type", "hash", 1);
        if !self.defined.contains(&sym) {
            self.define(&sym, "constant ", &format!("{{ptr, ptr}} {{ptr @rt_type_hash, ptr {t}}}"));
        }
        sym
    }

    /// A constant array; `null` if empty.
    fn table(&mut self, what: &str, ty: &str, list: &[String]) -> String {
        if list.is_empty() {
            return "null".into();
        }
        let s = self.fresh(what);
        self.define(&s, "constant ", &format!("[{} x {ty}] [{}]", list.len(), list.join(", ")));
        s
    }

    /// The types of a slot and of a group of slots.
    pub(crate) fn map_group(&mut self, k: Ty, v: Ty) -> (Ty, Ty) {
        let types = &mut self.p.types;
        // Large keys and elements are stored indirectly.
        let key = if types.size_align(k).0 > 128 { types.ptr(k) } else { k };
        let elem = if types.size_align(v).0 > 128 { types.ptr(v) } else { v };
        let field = |name: &str, ty| Field { name: name.into(), ty, embedded: false, tag: String::new() };
        let slot = types.mk(Kind::Struct(vec![field("key", key), field("elem", elem)]));
        let slots = types.mk(Kind::Array(8, slot));
        (slot, types.mk(Kind::Struct(vec![field("ctrl", Basic::Uint64.ty()), field("slots", slots)])))
    }

    /// The fields of abi.MapType after the common part (reflectdata/map.go).
    fn map_type(&mut self, k: Ty, v: Ty, tys: &mut Vec<&str>, vals: &mut Vec<String>) {
        let (slot, group) = self.map_group(k, v);
        let types = &mut self.p.types;
        let (ks, vs) = (types.size_align(k).0, types.size_align(v).0);
        let slot_size = types.size_align(slot).0;
        let elem_off = types.struct_layout(slot).0[1];
        let keys_off = types.struct_layout(group).0[1];
        let group_size = types.size_align(group).0;
        let flags = need_key_update(types, k) as u32
            | (hash_might_panic(types, k) as u32) << 1
            | ((ks > 128) as u32) << 2
            | ((vs > 128) as u32) << 3;
        for t in [k, v, group] {
            tys.push("ptr");
            let t = self.rtype(t);
            vals.push(format!("ptr {t}"));
        }
        let h = self.hasher(k);
        tys.push("ptr");
        vals.push(format!("ptr {h}"));
        for n in [group_size, keys_off, slot_size, keys_off + elem_off, slot_size, elem_off] {
            tys.push("i64");
            vals.push(format!("i64 {n}"));
        }
        tys.extend(["i32", "i32"]);
        vals.extend([format!("i32 {flags}"), "i32 0".into()]);
    }

    /// The abi.ITab of concrete type `t` for a non-empty interface.
    pub(crate) fn itab(&mut self, iface: Ty, t: Ty) -> String {
        let iu = self.p.types.under(iface);
        if let Some(s) = self.itabs.get(&(iu, t)) {
            return s.clone();
        }
        let name = format!("@itab.{}.{}", self.type_id(t), self.type_id(iu));
        self.itabs.insert((iu, t), name.clone());
        let Kind::Interface(m) = self.p.types.kind(iu).clone() else { unreachable!() };
        let head = format!("ptr {}, ptr {}, i64 {}", self.rtype(iu), self.rtype(t), self.type_hash(t) as u32);
        let mut v = vec![];
        for (n, _) in &m {
            let table = self.p.methods.get(&t).map_or(&[][..], |v| &v[..]);
            let f = table.iter().find(|x| x.name == *n).and_then(|x| x.func);
            let f = f.unwrap_or_else(|| panic!("{} lacks method {n}", self.p.types.name(t)));
            v.push(format!("ptr {}", self.symbol(f)));
        }
        let n = v.len();
        self.define(&name, "constant ", &format!("{{ptr, ptr, i64, [{n} x ptr]}} {{{head}, [{n} x ptr] [{}]}}", v.join(", ")));
        self.static_itabs.push(name.clone());
        name
    }
}

fn need_key_update(types: &Types, t: Ty) -> bool {
    match types.ukind(t) {
        // Floats have +0 and -0; strings may point into larger memory.
        Kind::Basic(b) => matches!(b, Basic::Float32 | Basic::Float64 | Basic::Complex64 | Basic::Complex128 | Basic::String),
        Kind::Interface(_) => true,
        Kind::Array(_, e) => need_key_update(types, *e),
        Kind::Struct(f) => f.iter().any(|f| need_key_update(types, f.ty)),
        _ => false,
    }
}
fn hash_might_panic(types: &Types, t: Ty) -> bool {
    match types.ukind(t) {
        Kind::Interface(_) => true,
        Kind::Array(_, e) => hash_might_panic(types, *e),
        Kind::Struct(f) => f.iter().any(|f| hash_might_panic(types, f.ty)),
        _ => false,
    }
}

