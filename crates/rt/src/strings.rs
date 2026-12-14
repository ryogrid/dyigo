//! Strings. Oracle: runtime/utf8.go. The rest is in Go.

use crate::bytes;
use crate::types::*;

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
