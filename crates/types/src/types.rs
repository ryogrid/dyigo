//! Interned types: identity is index equality (named types are nominal).

use dyigo_syntax::ast::ChanDir;
use std::collections::HashMap;

pub type Ty = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Basic {
    Bool, Int, Int8, Int16, Int32, Int64, Uint, Uint8, Uint16, Uint32, Uint64, Uintptr,
    Float32, Float64, String, UnsafePointer,
    UntypedBool, UntypedInt, UntypedRune, UntypedFloat, UntypedString, UntypedNil,
}

const BASICS: [(Basic, &str); 22] = {
    use Basic::*;
    [
        (Bool, "bool"), (Int, "int"), (Int8, "int8"), (Int16, "int16"), (Int32, "int32"), (Int64, "int64"),
        (Uint, "uint"), (Uint8, "uint8"), (Uint16, "uint16"), (Uint32, "uint32"), (Uint64, "uint64"),
        (Uintptr, "uintptr"), (Float32, "float32"), (Float64, "float64"), (String, "string"),
        (UnsafePointer, "unsafe.Pointer"), (UntypedBool, "untyped bool"), (UntypedInt, "untyped int"),
        (UntypedRune, "untyped rune"), (UntypedFloat, "untyped float"), (UntypedString, "untyped string"),
        (UntypedNil, "untyped nil"),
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
/// The empty tuple: the type of a call without results.
pub const VOID: Ty = 23;
pub const ANY: Ty = 24;
pub const ERROR: Ty = 25;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldT {
    pub name: String,
    pub ty: Ty,
    pub embedded: bool,
    pub tag: Vec<u8>,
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
    Struct(Vec<FieldT>),
    Func(Sig),
    /// Methods sorted by name; each type is a `Func`.
    Interface(Vec<(String, Ty)>),
    Tuple(Vec<Ty>),
}

#[derive(Clone, Debug)]
pub struct MethodDecl {
    pub name: String,
    pub ptr_recv: bool,
    pub sig: Ty,
    /// Index into the checker's object table.
    pub obj: u32,
}

#[derive(Clone, Debug)]
pub struct Named {
    /// Includes the package qualifier except for predeclared types.
    pub name: String,
    pub underlying: Ty,
    pub methods: Vec<MethodDecl>,
}

pub struct Types {
    kinds: Vec<Kind>,
    index: HashMap<Kind, Ty>,
    pub named: Vec<Named>,
}

impl Default for Types {
    fn default() -> Self {
        Self::new()
    }
}

impl Types {
    pub fn new() -> Types {
        let mut t = Types { kinds: vec![], index: HashMap::new(), named: vec![] };
        t.mk(Kind::Invalid);
        for (b, _) in BASICS {
            assert_eq!(t.mk(Kind::Basic(b)), b.ty());
        }
        assert_eq!(t.mk(Kind::Tuple(vec![])), VOID);
        assert_eq!(t.mk(Kind::Interface(vec![])), ANY);
        assert_eq!(t.new_named("error".into()), ERROR);
        let sig = t.mk(Kind::Func(Sig { params: vec![], results: vec![Basic::String.ty()], variadic: false }));
        t.named[0].underlying = t.mk(Kind::Interface(vec![("Error".into(), sig)]));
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
    pub fn new_named(&mut self, name: String) -> Ty {
        self.named.push(Named { name, underlying: INVALID, methods: vec![] });
        self.mk(Kind::Named(self.named.len() as u32 - 1))
    }
    pub fn ptr(&mut self, t: Ty) -> Ty {
        self.mk(Kind::Pointer(t))
    }
    pub fn slice(&mut self, t: Ty) -> Ty {
        self.mk(Kind::Slice(t))
    }
    /// The type of a result list: the type itself if there is one.
    pub fn tuple(&mut self, v: &[Ty]) -> Ty {
        if v.len() == 1 { v[0] } else { self.mk(Kind::Tuple(v.to_vec())) }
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
    pub fn elem_of_ptr(&self, t: Ty) -> Option<Ty> {
        match self.ukind(t) {
            Kind::Pointer(e) => Some(*e),
            _ => None,
        }
    }
    pub fn is_untyped(&self, t: Ty) -> bool {
        (Basic::UntypedBool.ty()..=Basic::UntypedNil.ty()).contains(&t)
    }
    pub fn is_interface(&self, t: Ty) -> bool {
        matches!(self.ukind(t), Kind::Interface(_))
    }
    pub fn is_integer(&self, t: Ty) -> bool {
        self.basic(t).is_some_and(|b| b.int_info().is_some() || matches!(b, Basic::UntypedInt | Basic::UntypedRune))
    }
    pub fn is_unsigned(&self, t: Ty) -> bool {
        self.basic(t).and_then(|b| b.int_info()).is_some_and(|i| !i.1)
    }
    pub fn is_float(&self, t: Ty) -> bool {
        matches!(self.basic(t), Some(Basic::Float32 | Basic::Float64 | Basic::UntypedFloat))
    }
    pub fn is_numeric(&self, t: Ty) -> bool {
        self.is_integer(t) || self.is_float(t)
    }
    pub fn is_string(&self, t: Ty) -> bool {
        matches!(self.basic(t), Some(Basic::String | Basic::UntypedString))
    }
    pub fn is_bool(&self, t: Ty) -> bool {
        matches!(self.basic(t), Some(Basic::Bool | Basic::UntypedBool))
    }
    pub fn has_nil(&self, t: Ty) -> bool {
        matches!(
            self.ukind(t),
            Kind::Pointer(_) | Kind::Slice(_) | Kind::Map(..) | Kind::Chan(..) | Kind::Func(_) | Kind::Interface(_)
                | Kind::Basic(Basic::UnsafePointer | Basic::UntypedNil)
        )
    }
    pub fn comparable(&self, t: Ty) -> bool {
        match self.ukind(t) {
            Kind::Slice(_) | Kind::Map(..) | Kind::Func(_) => false,
            Kind::Array(_, e) => self.comparable(*e),
            Kind::Struct(f) => f.iter().all(|f| self.comparable(f.ty)),
            _ => true,
        }
    }
    pub fn default_type(&self, t: Ty) -> Ty {
        match self.kind(t) {
            Kind::Basic(b) => match b {
                Basic::UntypedBool => Basic::Bool.ty(),
                Basic::UntypedInt => Basic::Int.ty(),
                Basic::UntypedRune => Basic::Int32.ty(),
                Basic::UntypedFloat => Basic::Float64.ty(),
                Basic::UntypedString => Basic::String.ty(),
                _ => t,
            },
            _ => t,
        }
    }

    /// Size and alignment on 64-bit targets. Oracle: types2/gcsizes.go.
    pub fn size_align(&self, t: Ty) -> (u64, u64) {
        match self.ukind(t) {
            Kind::Basic(b) => match b {
                Basic::Bool | Basic::Int8 | Basic::Uint8 | Basic::UntypedBool => (1, 1),
                Basic::Int16 | Basic::Uint16 => (2, 2),
                Basic::Int32 | Basic::Uint32 | Basic::Float32 => (4, 4),
                Basic::String | Basic::UntypedString => (16, 8),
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
            Kind::Invalid | Kind::Tuple(_) => (0, 1),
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
        let list = |v: &[Ty]| v.iter().map(|t| self.name(*t)).collect::<Vec<_>>().join(", ");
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
                        let tag = if f.tag.is_empty() { String::new() } else { format!(" {:?}", String::from_utf8_lossy(&f.tag)) };
                        let name = if f.embedded { String::new() } else { format!("{} ", f.name) };
                        format!("{name}{}{tag}", self.name(f.ty))
                    })
                    .collect();
                format!("struct {{ {} }}", f.join("; "))
            }
            Kind::Func(_) => format!("func{}", self.sig_name(t)),
            Kind::Interface(m) if m.is_empty() => "interface {}".into(),
            Kind::Interface(m) => {
                let m: Vec<_> = m.iter().map(|(n, t)| format!("{n}{}", self.sig_name(*t))).collect();
                format!("interface {{ {} }}", m.join("; "))
            }
            Kind::Tuple(v) => format!("({})", list(v)),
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
