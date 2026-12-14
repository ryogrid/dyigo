//! Data words of interface values that are not pointers. Oracle: convT16 to convTslice in
//! runtime/iface.go.

use crate::gc::alloc_raw;
use crate::types::{Slice, Str};

/// Small integers, so that they need no memory.
#[no_mangle]
pub static rt_small_ints: [u64; 256] = {
    let mut a = [0; 256];
    let mut i = 0;
    while i < 256 {
        a[i] = i as u64;
        i += 1;
    }
    a
};

unsafe fn boxed<T>(v: T, noscan: bool) -> *const u8 {
    let p: *mut T = alloc_raw(size_of::<T>(), noscan).cast();
    p.write(v);
    p.cast()
}

#[no_mangle]
pub unsafe extern "C" fn rt_conv16(v: u16) -> *const u8 {
    if v < 256 { (&raw const rt_small_ints[v as usize]).cast() } else { boxed(v, true) }
}
#[no_mangle]
pub unsafe extern "C" fn rt_conv32(v: u32) -> *const u8 {
    if v < 256 { (&raw const rt_small_ints[v as usize]).cast() } else { boxed(v, true) }
}
#[no_mangle]
pub unsafe extern "C" fn rt_conv64(v: u64) -> *const u8 {
    if v < 256 { (&raw const rt_small_ints[v as usize]).cast() } else { boxed(v, true) }
}
/// The zero value of strings and slices.
static ZERO: [u64; 3] = [0; 3];

#[no_mangle]
pub unsafe extern "C" fn rt_conv_string(ptr: *const u8, len: i64) -> *const u8 {
    if len == 0 { (&raw const ZERO).cast() } else { boxed(Str { ptr, len }, false) }
}
#[no_mangle]
pub unsafe extern "C" fn rt_conv_slice(ptr: *mut u8, len: i64, cap: i64) -> *const u8 {
    if ptr.is_null() { (&raw const ZERO).cast() } else { boxed(Slice { ptr, len, cap }, false) }
}
