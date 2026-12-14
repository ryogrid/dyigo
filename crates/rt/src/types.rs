//! Type descriptors. The M1 layout is private to dyigo; M3 switches to the
//! layouts of internal/abi (design decision D4).

use crate::panic::{runtime_error, throw_value};
use crate::{bytes, gc};
use std::ptr::null;
use std::sync::atomic::{AtomicPtr, Ordering};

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
    pub ty: *const RType,
    pub data: *mut u8,
}

// Kinds, numbered as in internal/abi.
pub const BOOL: u8 = 1;
pub const INT: u8 = 2;
pub const INT8: u8 = 3;
pub const INT16: u8 = 4;
pub const INT32: u8 = 5;
pub const INT64: u8 = 6;
pub const UINT: u8 = 7;
pub const UINT8: u8 = 8;
pub const UINT16: u8 = 9;
pub const UINT32: u8 = 10;
pub const UINT64: u8 = 11;
pub const UINTPTR: u8 = 12;
pub const FLOAT32: u8 = 13;
pub const FLOAT64: u8 = 14;
pub const COMPLEX64: u8 = 15;
pub const COMPLEX128: u8 = 16;
pub const ARRAY: u8 = 17;
pub const INTERFACE: u8 = 20;
pub const STRING: u8 = 24;
pub const STRUCT: u8 = 25;

pub const F_NOPTR: u8 = 1;
/// The interface data word is the value itself.
pub const F_DIRECT: u8 = 2;
pub const F_NAMED: u8 = 4;
pub const F_COMPARABLE: u8 = 8;

#[repr(C)]
pub struct RType {
    pub size: u64,
    pub kind: u8,
    pub flags: u8,
    pub align: u16,
    pub nfields: u32,
    pub name: Str,
    pub elem: *const RType,
    pub key: *const RType,
    pub len: i64,
    pub fields: *const Field,
    /// Sorted by name. For interfaces `func` is null.
    pub methods: *const Method,
    pub nmethods: u64,
}
#[repr(C)]
pub struct Field {
    pub ty: *const RType,
    pub offset: u64,
    pub blank: u64,
}
#[repr(C)]
pub struct Method {
    pub name: Str,
    pub sig: *const RType,
    /// Takes the interface data word as its first argument.
    pub func: *const u8,
}
unsafe impl Sync for RType {}

impl RType {
    pub unsafe fn methods(&self) -> &[Method] {
        if self.nmethods == 0 { &[] } else { std::slice::from_raw_parts(self.methods, self.nmethods as usize) }
    }
    pub unsafe fn fields(&self) -> &[Field] {
        if self.nfields == 0 { &[] } else { std::slice::from_raw_parts(self.fields, self.nfields as usize) }
    }
    pub unsafe fn name(&self) -> String {
        String::from_utf8_lossy(bytes(self.name)).into_owned()
    }
}

/// Pointer to the value an interface holds.
pub unsafe fn data_ptr(t: *const RType, data: &*mut u8) -> *const u8 {
    if (*t).flags & F_DIRECT != 0 { (data as *const *mut u8).cast() } else { *data }
}

unsafe fn itab_type(itab: *const *const RType) -> *const RType {
    if itab.is_null() { null() } else { *itab }
}
/// The type word of an interface value stored in memory.
unsafe fn iface_at(t: *const RType, p: *const u8) -> Eface {
    let [w, d] = *p.cast::<[*mut u8; 2]>();
    Eface { ty: if (*t).nmethods == 0 { w as *const RType } else { itab_type(w.cast()) }, data: d }
}

#[no_mangle]
pub unsafe extern "C" fn rt_eq(t: *const RType, a: *const u8, b: *const u8) -> bool {
    let ty = &*t;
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
        ARRAY => (0..ty.len as usize).all(|i| {
            let o = i * (*ty.elem).size as usize;
            rt_eq(ty.elem, a.add(o), b.add(o))
        }),
        STRUCT => ty.fields().iter().all(|f| f.blank != 0 || rt_eq(f.ty, a.add(f.offset as usize), b.add(f.offset as usize))),
        _ => std::slice::from_raw_parts(a, ty.size as usize) == std::slice::from_raw_parts(b, ty.size as usize),
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_iface_eq(t1: *const RType, d1: *mut u8, t2: *const RType, d2: *mut u8) -> bool {
    if t1 != t2 {
        return false;
    }
    if t1.is_null() {
        return true;
    }
    if (*t1).flags & F_COMPARABLE == 0 {
        runtime_error(format!("comparing uncomparable type {}", (*t1).name()));
    }
    rt_eq(t1, data_ptr(t1, &d1), data_ptr(t1, &d2))
}

fn mix(h: u64, v: u64) -> u64 {
    let m = ((h ^ v) as u128).wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835);
    (m as u64) ^ ((m >> 64) as u64)
}

pub unsafe fn hash(t: *const RType, p: *const u8, h: u64) -> u64 {
    let ty = &*t;
    let float = |h: u64, f: f64| {
        if f == 0.0 {
            mix(h, 0)
        } else if f.is_nan() {
            mix(h, gc::random()) // NaN != NaN
        } else {
            mix(h, f.to_bits())
        }
    };
    let raw = |b: &[u8]| {
        let mut h = mix(h, b.len() as u64);
        for c in b.chunks(8) {
            let mut w = [0; 8];
            w[..c.len()].copy_from_slice(c);
            h = mix(h, u64::from_le_bytes(w));
        }
        h
    };
    match ty.kind {
        FLOAT32 => float(h, *p.cast::<f32>() as f64),
        FLOAT64 => float(h, *p.cast::<f64>()),
        COMPLEX64 => (*p.cast::<[f32; 2]>()).iter().fold(h, |h, f| float(h, *f as f64)),
        COMPLEX128 => (*p.cast::<[f64; 2]>()).iter().fold(h, |h, f| float(h, *f)),
        STRING => raw(bytes(*p.cast())),
        INTERFACE => {
            let e = iface_at(t, p);
            if e.ty.is_null() {
                return h;
            }
            if (*e.ty).flags & F_COMPARABLE == 0 {
                runtime_error(format!("hash of unhashable type {}", (*e.ty).name()));
            }
            hash(e.ty, data_ptr(e.ty, &e.data), mix(h, e.ty as u64))
        }
        ARRAY => (0..ty.len as usize).fold(h, |h, i| hash(ty.elem, p.add(i * (*ty.elem).size as usize), h)),
        STRUCT => ty.fields().iter().filter(|f| f.blank == 0).fold(h, |h, f| hash(f.ty, p.add(f.offset as usize), h)),
        _ => raw(std::slice::from_raw_parts(p, ty.size as usize)),
    }
}

// ---- dynamic interface conversion

struct ItabEntry {
    iface: *const RType,
    ty: *const RType,
    itab: *const *const u8,
    next: *mut ItabEntry,
}
static ITABS: AtomicPtr<ItabEntry> = AtomicPtr::new(std::ptr::null_mut());

/// Index of the first missing method, or the itab. An itab is the type followed
/// by the method pointers. Itabs hold no heap pointers, so they live outside it.
unsafe fn find_itab(iface: *const RType, t: *const RType) -> Result<*const *const u8, usize> {
    let mut e = ITABS.load(Ordering::Acquire);
    while !e.is_null() {
        if (*e).iface == iface && (*e).ty == t {
            return Ok((*e).itab);
        }
        e = (*e).next;
    }
    let mut v = vec![t as *const u8];
    for (i, m) in (*iface).methods().iter().enumerate() {
        match (*t).methods().iter().find(|x| x.sig == m.sig && bytes(x.name) == bytes(m.name)) {
            Some(x) => v.push(x.func),
            None => return Err(i),
        }
    }
    let itab = Box::leak(v.into_boxed_slice()).as_ptr();
    let n = Box::into_raw(Box::new(ItabEntry { iface, ty: t, itab, next: ITABS.load(Ordering::Acquire) }));
    while let Err(cur) = ITABS.compare_exchange((*n).next, n, Ordering::AcqRel, Ordering::Acquire) {
        (*n).next = cur;
    }
    Ok(itab)
}

/// The itab for `t` as `iface`, or null.
#[no_mangle]
pub unsafe extern "C" fn rt_itab(iface: *const RType, t: *const RType) -> *const *const u8 {
    if t.is_null() { null() } else { find_itab(iface, t).unwrap_or(null()) }
}

/// Panics for a failed `x.(want)`, where x has static type `stat` and dynamic type `have`.
#[no_mangle]
pub unsafe extern "C" fn rt_panic_assert(stat: *const RType, have: *const RType, want: *const RType) -> ! {
    let (s, w) = ((*stat).name(), (*want).name());
    // Type names in messages spell the empty interface as "interface {}".
    let msg = if have.is_null() {
        format!("interface conversion: {} is nil, not {w}", if (*want).kind == INTERFACE && (*stat).flags & F_NAMED == 0 { "interface".to_string() } else { s })
    } else if (*want).kind == INTERFACE {
        let i = find_itab(want, have).err().unwrap_or(0);
        let m = String::from_utf8_lossy(bytes((&(*want).methods())[i].name)).into_owned();
        // Unexported names carry their package path.
        let m = m.rsplit('.').next().unwrap();
        format!("interface conversion: {} is not {w}: missing method {m}", (*have).name())
    } else {
        format!("interface conversion: {s} is {}, not {w}", (*have).name())
    };
    throw_value(msg)
}
