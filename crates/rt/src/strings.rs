//! Strings and slices. Oracle: runtime/string.go, runtime/slice.go.

use crate::gc::{alloc_raw, round_up_size};
use crate::iface::rt_small_ints;
use crate::types::*;
use crate::{bytes, runtime_error, sched};
use std::ptr::{copy, copy_nonoverlapping, null, null_mut};

/// The size of the buffers in stack frames that generated code passes as `buf`, or null.
const TMP_BUF: usize = 32;

/// Memory for bytes: the buffer if they fit.
unsafe fn room(buf: *mut u8, n: usize) -> *mut u8 {
    if !buf.is_null() && n <= TMP_BUF { buf } else { alloc_raw(n, true) }
}
pub unsafe fn new_string(b: &[u8]) -> Str {
    new_string_in(null_mut(), b)
}
unsafe fn new_string_in(buf: *mut u8, b: &[u8]) -> Str {
    if b.is_empty() {
        return Str { ptr: null(), len: 0 };
    }
    let p = room(buf, b.len());
    copy_nonoverlapping(b.as_ptr(), p, b.len());
    Str { ptr: p, len: b.len() as i64 }
}

/// The only operand of a concatenation that is not empty: it is the result, unless it is on the
/// stack and the result, for which there is no buffer, may live longer.
unsafe fn single(buf: *mut u8, s: Str) -> Str {
    let g = sched::getg();
    if buf.is_null() && ((*g).stack_lo..(*g).stack_hi).contains(&(s.ptr as usize)) { new_string(bytes(s)) } else { s }
}
#[no_mangle]
pub unsafe extern "C" fn rt_concat(buf: *mut u8, a: *const u8, an: i64, b: *const u8, bn: i64) -> Str {
    if an == 0 {
        return single(buf, Str { ptr: b, len: bn });
    }
    if bn == 0 {
        return single(buf, Str { ptr: a, len: an });
    }
    let p = room(buf, (an + bn) as usize);
    copy_nonoverlapping(a, p, an as usize);
    copy_nonoverlapping(b, p.add(an as usize), bn as usize);
    Str { ptr: p, len: an + bn }
}
#[no_mangle]
pub unsafe extern "C" fn rt_concat_n(buf: *mut u8, parts: *const Str, n: i64) -> Str {
    let parts = std::slice::from_raw_parts(parts, n as usize);
    let total = parts.iter().map(|p| p.len).sum::<i64>();
    let mut nonempty = parts.iter().filter(|p| p.len > 0);
    match (nonempty.next(), nonempty.next()) {
        (None, _) => return Str { ptr: null(), len: 0 },
        (Some(p), None) => return single(buf, *p),
        _ => {}
    }
    let p = room(buf, total as usize);
    let mut at = p;
    for s in parts {
        copy_nonoverlapping(bytes(*s).as_ptr(), at, s.len as usize);
        at = at.add(s.len as usize);
    }
    Str { ptr: p, len: total }
}
#[no_mangle]
pub unsafe extern "C" fn rt_strcmp(a: *const u8, an: i64, b: *const u8, bn: i64) -> i32 {
    if a == b {
        return an.cmp(&bn) as i32;
    }
    bytes(Str { ptr: a, len: an }).cmp(bytes(Str { ptr: b, len: bn })) as i32
}

/// Decodes one rune: the rune in the low 32 bits, its width above. Invalid
/// encodings yield U+FFFD with width 1. Oracle: decoderune in runtime/utf8.go.
#[no_mangle]
pub unsafe extern "C" fn rt_decode_rune(p: *const u8, n: i64, i: i64) -> i64 {
    let left = n - i;
    let at = |k: usize| *p.add(i as usize + k) as u32;
    // A continuation byte, without its mark.
    let tail = |k: usize| if at(k) & 0xc0 == 0x80 { Some(at(k) & 0x3f) } else { None };
    let c = at(0);
    let rune = match c {
        0..=0x7f => return c as i64 | 1 << 32,
        0xc2..=0xdf if left > 1 => tail(1).map(|a| ((c & 0x1f) << 6 | a, 2)),
        0xe0..=0xef if left > 2 => match (tail(1), tail(2)) {
            (Some(a), Some(b)) => Some(((c & 0xf) << 12 | a << 6 | b, 3)).filter(|r| r.0 > 0x7ff && !(0xd800..=0xdfff).contains(&r.0)),
            _ => None,
        },
        0xf0..=0xf4 if left > 3 => match (tail(1), tail(2), tail(3)) {
            (Some(a), Some(b), Some(d)) => Some(((c & 7) << 18 | a << 12 | b << 6 | d, 4)).filter(|r| r.0 > 0xffff && r.0 <= 0x10ffff),
            _ => None,
        },
        _ => None,
    };
    let (r, width) = rune.unwrap_or((0xfffd, 1));
    r as i64 | width << 32
}
#[no_mangle]
pub unsafe extern "C" fn rt_rune_to_string(buf: *mut u8, r: i64) -> Str {
    let c = u32::try_from(r).ok().and_then(char::from_u32).unwrap_or('\u{fffd}');
    new_string_in(buf, c.encode_utf8(&mut [0; 4]).as_bytes())
}
#[no_mangle]
pub unsafe extern "C" fn rt_bytes_to_string(buf: *mut u8, p: *const u8, n: i64) -> Str {
    if n == 1 {
        return Str { ptr: (&raw const rt_small_ints[*p as usize]).cast(), len: 1 };
    }
    new_string_in(buf, bytes(Str { ptr: p, len: n }))
}
#[no_mangle]
pub unsafe extern "C" fn rt_string_to_bytes(out: *mut Slice, buf: *mut u8, p: *const u8, n: i64) {
    let cap = if !buf.is_null() && n as usize <= TMP_BUF { TMP_BUF } else { round_up_size(n as usize, true) };
    let b = room(buf, cap);
    if n > 0 {
        copy_nonoverlapping(p, b, n as usize);
    }
    *out = Slice { ptr: b, len: n, cap: cap as i64 };
}
#[no_mangle]
pub unsafe extern "C" fn rt_runes_to_string(buf: *mut u8, p: *const i32, n: i64) -> Str {
    let r = if n == 0 { &[][..] } else { std::slice::from_raw_parts(p, n as usize) };
    let char = |r: &i32| char::from_u32(*r as u32).unwrap_or('\u{fffd}');
    let len = r.iter().map(|r| char(r).len_utf8()).sum::<usize>();
    if len == 0 {
        return Str { ptr: null(), len: 0 };
    }
    let b = room(buf, len);
    let out = std::slice::from_raw_parts_mut(b, len);
    let mut at = 0;
    for x in r {
        at += char(x).encode_utf8(&mut out[at..]).len();
    }
    Str { ptr: b, len: len as i64 }
}
#[no_mangle]
pub unsafe extern "C" fn rt_string_to_runes(out: *mut Slice, buf: *mut i32, p: *const u8, n: i64) {
    let (mut i, mut count) = (0, 0);
    while i < n {
        i += rt_decode_rune(p, n, i) >> 32;
        count += 1;
    }
    let small = !buf.is_null() && count <= TMP_BUF;
    let cap = if small { TMP_BUF } else { round_up_size(count * 4, true) / 4 };
    let b = if small { buf } else { alloc_raw(cap * 4, true).cast() };
    (i, count) = (0, 0);
    while i < n {
        let r = rt_decode_rune(p, n, i);
        *b.add(count) = r as i32;
        i += r >> 32;
        count += 1;
    }
    *out = Slice { ptr: b.cast(), len: count as i64, cap: cap as i64 };
}

#[no_mangle]
pub unsafe extern "C" fn rt_makeslice(out: *mut Slice, elem: *const Type, len: i64, cap: i64) {
    let size = (*elem).size as i64;
    let too_big = |n: i64| n < 0 || n.checked_mul(size).is_none_or(|b| b > 1 << 47);
    if too_big(len) {
        runtime_error("makeslice: len out of range");
    }
    if too_big(cap) || len > cap {
        runtime_error("makeslice: cap out of range");
    }
    *out = Slice { ptr: alloc_raw((cap * size) as usize, (*elem).noscan()), len, cap };
}

/// Pointer and capacity of the slice when it has been grown to hold `extra` more elements.
/// The capacity follows runtime/slice.go growslice.
#[no_mangle]
pub unsafe extern "C" fn rt_growslice(ptr: *mut u8, len: i64, old_cap: i64, elem: *const Type, extra: i64) -> Pair {
    let Some(need) = len.checked_add(extra) else {
        runtime_error("growslice: len out of range");
    };
    let size = (*elem).size as usize;
    if size == 0 {
        let p = if ptr.is_null() { alloc_raw(0, true) } else { ptr };
        return Pair(p as usize, need as usize);
    }
    let mut cap = old_cap;
    if need > cap * 2 {
        cap = need;
    } else if old_cap < 256 {
        cap *= 2;
    } else {
        while cap < need {
            cap += (cap + 3 * 256) >> 2;
        }
    }
    let Some(b) = (cap as usize).checked_mul(size).filter(|b| *b < 1 << 47) else {
        runtime_error("growslice: len out of range");
    };
    let b = round_up_size(b, (*elem).noscan());
    let p = alloc_raw(b, (*elem).noscan());
    if len > 0 {
        copy_nonoverlapping(ptr, p, len as usize * size);
    }
    Pair(p as usize, b / size)
}

#[no_mangle]
pub unsafe extern "C" fn rt_copy(dst: *mut u8, dn: i64, src: *const u8, sn: i64, size: i64) -> i64 {
    let n = dn.min(sn);
    if n > 0 {
        copy(src, dst, (n * size) as usize);
    }
    n
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_like_std() {
        let check = |b: &[u8]| {
            let got = unsafe { rt_decode_rune(b.as_ptr(), b.len() as i64, 0) };
            let want = (1..=b.len().min(4)).find_map(|n| Some((std::str::from_utf8(&b[..n]).ok()?.chars().next()? as i64, n as i64)));
            let (r, w) = want.unwrap_or((0xfffd, 1));
            assert_eq!(got, r | w << 32, "{b:x?}");
        };
        const BYTES: [u8; 22] =
            [0, 0x41, 0x7f, 0x80, 0x8f, 0x90, 0x9f, 0xa0, 0xbf, 0xc0, 0xc1, 0xc2, 0xdf, 0xe0, 0xe1, 0xed, 0xef, 0xf0, 0xf1, 0xf4, 0xf5, 0xff];
        for a in BYTES {
            check(&[a]);
            for b in BYTES {
                check(&[a, b]);
                for c in BYTES {
                    check(&[a, b, c]);
                    BYTES.iter().for_each(|d| check(&[a, b, c, *d]));
                }
            }
        }
    }
}
