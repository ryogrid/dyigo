//! Concrete interned types: identity is index equality (named types are nominal).

use std::collections::HashMap;

pub type Ty = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Basic {
    Bool, Int, Int8, Int16, Int32, Int64, Uint, Uint8, Uint16, Uint32, Uint64, Uintptr,
    Float32, Float64, Complex64, Complex128, String, UnsafePointer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChanDir { Both, Send, Recv }

const BASICS: [(Basic, &str); 18] = {
    use Basic::*;
    [
        (Bool, "bool"), (Int, "int"), (Int8, "int8"), (Int16, "int16"), (Int32, "int32"), (Int64, "int64"),
        (Uint, "uint"), (Uint8, "uint8"), (Uint16, "uint16"), (Uint32, "uint32"), (Uint64, "uint64"),
        (Uintptr, "uintptr"), (Float32, "float32"), (Float64, "float64"), (Complex64, "complex64"),
        (Complex128, "complex128"), (String, "string"), (UnsafePointer, "unsafe.Pointer"),
    ]
};

impl Basic {
    pub const fn ty(self) -> Ty {
        self as Ty + 1
    }
    /// (bits, signed) of a sized integer type.
    pub fn int_info(self) -> Option<(u32, bool)> {
        use Basic::*;
        Some(match self {
            Int | Int64 => (64, true),
            Int8 => (8, true),
            Int16 => (16, true),
            Int32 => (32, true),
            Uint | Uint64 | Uintptr => (64, false),
            Uint8 => (8, false),
            Uint16 => (16, false),
            Uint32 => (32, false),
            _ => return None,
        })
    }
}

pub const INVALID: Ty = 0;
/// The empty interface.
pub const ANY: Ty = 19;
/// The state of a map iteration, as large as internal/runtime/maps.Iter.
pub const MAP_ITER: Ty = 20;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Field {
    /// Unexported names are qualified by the package path for identity.
    pub name: String,
    pub ty: Ty,
    pub embedded: bool,
    pub tag: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sig {
    pub params: Vec<Ty>,
    pub results: Vec<Ty>,
    /// The last parameter has slice type.
    pub variadic: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Invalid,
    Basic(Basic),
    Named(u32),
    Pointer(Ty),
    Slice(Ty),
    Array(i64, Ty),
    Map(Ty, Ty),
    Chan(ChanDir, Ty),
    Struct(Vec<Field>),
    Func(Sig),
    /// Methods in the order of `method_order`; each type is a `Func`.
    Interface(Vec<(String, Ty)>),
}

#[derive(Clone, Debug)]
pub struct MethodDecl {
    /// Qualified like field names.
    pub name: String,
    pub ptr_recv: bool,
    /// The lowering's handle of the declaration.
    pub decl: u32,
    /// Filled in on first use; INVALID before.
    pub sig: Ty,
    /// Has type parameters of its own (Go 1.27), so it is in no method set.
    pub generic: bool,
}

#[derive(Clone, Debug)]
pub struct Named {
    /// As reflect prints it: package name, type name, type arguments.
    pub name: String,
    /// Import path of the package; empty for predeclared types.
    pub pkg: String,
    pub underlying: Ty,
    pub methods: Vec<MethodDecl>,
}

pub struct Types {
    kinds: Vec<Kind>,
    index: HashMap<Kind, Ty>,
    pub named: Vec<Named>,
    /// Names of packages by import path.
    pub packages: HashMap<String, String>,
}

impl Default for Types {
    fn default() -> Self {
        Self::new()
    }
}

impl Types {
    pub fn new() -> Types {
        let mut t = Types { kinds: vec![], index: HashMap::new(), named: vec![], packages: HashMap::new() };
        t.mk(Kind::Invalid);
        for (b, _) in BASICS {
            assert_eq!(t.mk(Kind::Basic(b)), b.ty());
        }
        assert_eq!(t.mk(Kind::Interface(vec![])), ANY);
        assert_eq!(t.mk(Kind::Array(12, Basic::UnsafePointer.ty())), MAP_ITER);
        t
    }

    pub fn mk(&mut self, k: Kind) -> Ty {
        if let Some(t) = self.index.get(&k) {
            return *t;
        }
        let t = self.kinds.len() as Ty;
        self.kinds.push(k.clone());
        self.index.insert(k, t);
        t
    }
    pub fn new_named(&mut self, name: String, pkg: String) -> Ty {
        self.named.push(Named { name, pkg, underlying: INVALID, methods: vec![] });
        self.mk(Kind::Named(self.named.len() as u32 - 1))
    }
    pub fn ptr(&mut self, t: Ty) -> Ty {
        self.mk(Kind::Pointer(t))
    }
    pub fn slice(&mut self, t: Ty) -> Ty {
        self.mk(Kind::Slice(t))
    }
    /// All types are numbered below this.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.kinds.len()
    }
    pub fn kind(&self, t: Ty) -> &Kind {
        &self.kinds[t as usize]
    }
    pub fn under(&self, mut t: Ty) -> Ty {
        while let Kind::Named(n) = self.kind(t) {
            t = self.named[*n as usize].underlying;
        }
        t
    }
    pub fn ukind(&self, t: Ty) -> &Kind {
        self.kind(self.under(t))
    }
    pub fn as_named(&self, t: Ty) -> Option<&Named> {
        match self.kind(t) {
            Kind::Named(n) => Some(&self.named[*n as usize]),
            _ => None,
        }
    }
    pub fn basic(&self, t: Ty) -> Option<Basic> {
        match self.ukind(t) {
            Kind::Basic(b) => Some(*b),
            _ => None,
        }
    }
    /// The element of a pointer, slice, array, channel or map type.
    pub fn elem(&self, t: Ty) -> Ty {
        match self.ukind(t) {
            Kind::Pointer(e) | Kind::Slice(e) | Kind::Array(_, e) | Kind::Map(_, e) | Kind::Chan(_, e) => *e,
            k => panic!("no element type: {k:?}"),
        }
    }
    pub fn elem_of_ptr(&self, t: Ty) -> Option<Ty> {
        match self.ukind(t) {
            Kind::Pointer(e) => Some(*e),
            _ => None,
        }
    }
    pub fn is_interface(&self, t: Ty) -> bool {
        matches!(self.ukind(t), Kind::Interface(_))
    }
    pub fn is_empty_interface(&self, t: Ty) -> bool {
        matches!(self.ukind(t), Kind::Interface(m) if m.is_empty())
    }
    pub fn is_integer(&self, t: Ty) -> bool {
        self.basic(t).is_some_and(|b| b.int_info().is_some())
    }
    pub fn is_unsigned(&self, t: Ty) -> bool {
        self.basic(t).and_then(|b| b.int_info()).is_some_and(|i| !i.1)
    }
    pub fn is_float(&self, t: Ty) -> bool {
        matches!(self.basic(t), Some(Basic::Float32 | Basic::Float64))
    }
    pub fn is_complex(&self, t: Ty) -> bool {
        matches!(self.basic(t), Some(Basic::Complex64 | Basic::Complex128))
    }
    pub fn is_string(&self, t: Ty) -> bool {
        self.basic(t) == Some(Basic::String)
    }
    pub fn comparable(&self, t: Ty) -> bool {
        match self.ukind(t) {
            Kind::Slice(_) | Kind::Map(..) | Kind::Func(_) => false,
            Kind::Array(_, e) => self.comparable(*e),
            Kind::Struct(f) => f.iter().all(|f| self.comparable(f.ty)),
            _ => true,
        }
    }
    /// Is the interface data word of this type the value itself? It can be a
    /// struct or array around a pointer. Oracle: types.IsDirectIface.
    pub fn is_direct(&self, t: Ty) -> bool {
        self.size_align(t).0 == 8 && self.has_pointers(t)
    }

    /// Size and alignment on 64-bit targets. Oracle: types2/gcsizes.go.
    pub fn size_align(&self, t: Ty) -> (u64, u64) {
        match self.ukind(t) {
            Kind::Basic(b) => match b {
                Basic::Bool | Basic::Int8 | Basic::Uint8 => (1, 1),
                Basic::Int16 | Basic::Uint16 => (2, 2),
                Basic::Int32 | Basic::Uint32 | Basic::Float32 => (4, 4),
                Basic::Complex64 => (8, 4),
                Basic::String | Basic::Complex128 => (16, 8),
                _ => (8, 8),
            },
            Kind::Slice(_) => (24, 8),
            Kind::Interface(_) => (16, 8),
            Kind::Array(n, e) => {
                let (s, a) = self.size_align(*e);
                (s * *n as u64, a)
            }
            Kind::Struct(_) => {
                let (_, size, align) = self.struct_layout(t);
                (size, align)
            }
            Kind::Invalid => (0, 1),
            _ => (8, 8),
        }
    }
    /// Field offsets, size and alignment. A trailing zero-size field gets one
    /// byte so that its address stays inside the object.
    pub fn struct_layout(&self, t: Ty) -> (Vec<u64>, u64, u64) {
        let Kind::Struct(fields) = self.ukind(t) else { panic!("not a struct") };
        let (mut off, mut align, mut offs, mut last) = (0u64, 1, vec![], 1);
        for f in fields {
            let (s, a) = self.size_align(f.ty);
            off = off.next_multiple_of(a);
            offs.push(off);
            off += s;
            align = align.max(a);
            last = s;
        }
        if last == 0 && off > 0 {
            off += 1;
        }
        (offs, off.next_multiple_of(align), align)
    }
    pub fn has_pointers(&self, t: Ty) -> bool {
        match self.ukind(t) {
            Kind::Basic(b) => matches!(b, Basic::String | Basic::UnsafePointer),
            Kind::Array(n, e) => *n > 0 && self.has_pointers(*e),
            Kind::Struct(f) => f.iter().any(|f| self.has_pointers(f.ty)),
            _ => true,
        }
    }

    pub fn name(&self, t: Ty) -> String {
        match self.kind(t) {
            Kind::Invalid => "invalid type".into(),
            Kind::Basic(b) => BASICS[*b as usize].1.into(),
            Kind::Named(n) => self.named[*n as usize].name.clone(),
            Kind::Pointer(e) => format!("*{}", self.name(*e)),
            Kind::Slice(e) => format!("[]{}", self.name(*e)),
            Kind::Array(n, e) => format!("[{n}]{}", self.name(*e)),
            Kind::Map(k, v) => format!("map[{}]{}", self.name(*k), self.name(*v)),
            Kind::Chan(d, e) => match d {
                ChanDir::Both if matches!(self.kind(*e), Kind::Chan(ChanDir::Recv, _)) => format!("chan ({})", self.name(*e)),
                ChanDir::Both => format!("chan {}", self.name(*e)),
                ChanDir::Send => format!("chan<- {}", self.name(*e)),
                ChanDir::Recv => format!("<-chan {}", self.name(*e)),
            },
            Kind::Struct(f) if f.is_empty() => "struct {}".into(),
            Kind::Struct(f) => {
                let f: Vec<_> = f
                    .iter()
                    .map(|f| {
                        let tag = if f.tag.is_empty() { String::new() } else { format!(" {:?}", f.tag) };
                        let name = if f.embedded { String::new() } else { format!("{} ", unqualified(&f.name)) };
                        format!("{name}{}{tag}", self.name(f.ty))
                    })
                    .collect();
                format!("struct {{ {} }}", f.join("; "))
            }
            Kind::Func(_) => format!("func{}", self.sig_name(t)),
            Kind::Interface(m) if m.is_empty() => "interface {}".into(),
            Kind::Interface(m) => {
                let m: Vec<_> = m.iter().map(|(n, t)| {
                    let pkg = n.rsplit_once('.').map(|(p, _)| format!("{}.", self.packages.get(p).map_or(p, |s| s)));
                    format!("{}{}{}", pkg.unwrap_or_default(), unqualified(n), self.sig_name(*t))
                }).collect();
                format!("interface {{ {} }}", m.join("; "))
            }
        }
    }
    fn sig_name(&self, t: Ty) -> String {
        let Kind::Func(s) = self.kind(t) else { return "?".into() };
        let mut p: Vec<_> = s.params.iter().map(|t| self.name(*t)).collect();
        if s.variadic {
            let l = p.last_mut().unwrap();
            *l = format!("...{}", &l[2..]);
        }
        let r: Vec<_> = s.results.iter().map(|t| self.name(*t)).collect();
        match r.len() {
            0 => format!("({})", p.join(", ")),
            1 => format!("({}) {}", p.join(", "), r[0]),
            _ => format!("({}) ({})", p.join(", "), r.join(", ")),
        }
    }
}

/// A field or method name without its package path.
pub fn unqualified(name: &str) -> &str {
    name.rsplit('.').next().unwrap()
}

/// The order of methods in descriptors: exported ones first, then by name and package.
pub fn method_order(name: &str) -> (bool, &str, &str) {
    (name.contains('.'), unqualified(name), name)
}
