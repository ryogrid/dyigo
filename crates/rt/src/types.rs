//! Type descriptors with the layouts of internal/abi, and equality.

use crate::{bytes, uncomparable};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Str {
    pub ptr: *const u8,
    pub len: i64,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Slice {
    pub ptr: *mut u8,
    pub len: i64,
    pub cap: i64,
}
/// An interface value with a type word (not an itab).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Eface {
    pub ty: *const Type,
    pub data: *mut u8,
}
/// Two words, returned in registers.
#[repr(C)]
pub struct Pair(pub usize, pub usize);

// abi.Kind
const FLOAT32: u8 = 13;
const FLOAT64: u8 = 14;
const COMPLEX64: u8 = 15;
const COMPLEX128: u8 = 16;
const ARRAY: u8 = 17;
const INTERFACE: u8 = 20;
const STRING: u8 = 24;
const STRUCT: u8 = 25;

// abi.TFlag
const REGULAR_MEMORY: u8 = 1 << 3;
const DIRECT_IFACE: u8 = 1 << 5;

/// abi.Type
#[repr(C)]
pub struct Type {
    pub size: usize,
    /// Size of the prefix that can contain pointers.
    pub ptr_bytes: usize,
    pub hash: u32,
    tflag: u8,
    align: u8,
    field_align: u8,
    kind: u8,
    /// Func value, null for types that cannot be compared.
    equal: *const u8,
    gc_data: *const u8,
    str_: i32,
    ptr_to_this: i32,
}
#[repr(C)]
struct ArrayType {
    t: Type,
    elem: *const Type,
    slice: *const Type,
    len: usize,
}
#[repr(C)]
struct StructType {
    t: Type,
    pkg_path: *const u8,
    fields: *const Field,
    nfields: usize,
}
#[repr(C)]
struct Field {
    name: *const u8,
    ty: *const Type,
    offset: usize,
}
#[repr(C)]
struct InterfaceType {
    t: Type,
    pkg_path: *const u8,
    methods: *const u8,
    nmethods: usize,
}

impl Type {
    pub fn noscan(&self) -> bool {
        self.ptr_bytes == 0
    }
}
impl Field {
    unsafe fn is_blank(&self) -> bool {
        // abi.Name: flags, length as varint, text.
        *self.name.add(1) == 1 && *self.name.add(2) == b'_'
    }
    unsafe fn can_panic(&self) -> bool {
        !self.is_blank() && has_interface(self.ty)
    }
}

/// The type word and data of an interface value stored in memory.
unsafe fn iface_at(t: *const Type, p: *const u8) -> Eface {
    let [w, data] = *p.cast::<[*mut u8; 2]>();
    let ty = if (*t.cast::<InterfaceType>()).nmethods == 0 || w.is_null() {
        w as *const Type
    } else {
        *w.cast::<*const Type>().add(1) // abi.ITab.Type
    };
    Eface { ty, data }
}

#[no_mangle]
pub unsafe extern "C" fn rt_eq(t: *const Type, a: *const u8, b: *const u8) -> bool {
    let ty = &*t;
    if ty.tflag & REGULAR_MEMORY != 0 {
        return std::slice::from_raw_parts(a, ty.size) == std::slice::from_raw_parts(b, ty.size);
    }
    match ty.kind {
        FLOAT32 => *a.cast::<f32>() == *b.cast::<f32>(),
        FLOAT64 => *a.cast::<f64>() == *b.cast::<f64>(),
        COMPLEX64 => *a.cast::<[f32; 2]>() == *b.cast::<[f32; 2]>(),
        COMPLEX128 => *a.cast::<[f64; 2]>() == *b.cast::<[f64; 2]>(),
        STRING => bytes(*a.cast()) == bytes(*b.cast()),
        INTERFACE => {
            let (x, y) = (iface_at(t, a), iface_at(t, b));
            rt_iface_eq(x.ty, x.data, y.ty, y.data)
        }
        ARRAY => {
            let t = &*t.cast::<ArrayType>();
            (0..t.len).all(|i| {
                let o = i * (*t.elem).size;
                rt_eq(t.elem, a.add(o), b.add(o))
            })
        }
        STRUCT => {
            let t = &*t.cast::<StructType>();
            let fields = std::slice::from_raw_parts(if t.nfields == 0 { std::ptr::dangling() } else { t.fields }, t.nfields);
            let at = |f: &Field| (f.ty, a.add(f.offset), b.add(f.offset));
            // Runs of fields whose comparison cannot panic: cheap parts first, like gc.
            fields.chunk_by(|f, g| !f.can_panic() && !g.can_panic()).all(|run| {
                let mut run = run.iter().filter(|f| !f.is_blank()).map(at);
                !run.clone().any(|(t, a, b)| differ(t, a, b)) && run.all(|(t, a, b)| rt_eq(t, a, b))
            })
        }
        _ => std::slice::from_raw_parts(a, ty.size) == std::slice::from_raw_parts(b, ty.size),
    }
}

unsafe fn has_interface(t: *const Type) -> bool {
    match (*t).kind {
        INTERFACE => true,
        ARRAY => has_interface((*t.cast::<ArrayType>()).elem),
        STRUCT => {
            let t = &*t.cast::<StructType>();
            (0..t.nfields).any(|i| has_interface((*t.fields.add(i)).ty))
        }
        _ => false,
    }
}
/// A cheap test that does not follow pointers.
unsafe fn differ(t: *const Type, a: *const u8, b: *const u8) -> bool {
    match (*t).kind {
        _ if (*t).tflag & REGULAR_MEMORY != 0 => !rt_eq(t, a, b),
        STRING => (*a.cast::<Str>()).len != (*b.cast::<Str>()).len,
        _ => false,
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_iface_eq(t1: *const Type, d1: *mut u8, t2: *const Type, d2: *mut u8) -> bool {
    if t1 != t2 {
        return false;
    }
    if t1.is_null() {
        return true;
    }
    if (*t1).equal.is_null() {
        uncomparable(t1);
    }
    // Values stored directly in the data word are pointers, or contain just one.
    if (*t1).tflag & DIRECT_IFACE != 0 { d1 == d2 } else { rt_eq(t1, d1, d2) }
}
