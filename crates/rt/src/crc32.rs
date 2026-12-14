//! CRC-32 with the instructions of the processor, for overlay/hash/crc32. Algorithm: Gopal et al., "Fast CRC
//! Computation for Generic Polynomials Using PCLMULQDQ Instruction", Intel 2009, as in crc32_amd64.s.

use std::arch::x86_64::*;

/// x^n modulo the polynomial, reflected, for folding by 64 and by 16 bytes.
struct Constants {
    by64: (i64, i64),
    by16: (i64, i64),
}
const IEEE: Constants = Constants { by64: (0x154442bd4, 0x1c6e41596), by16: (0x1751997d0, 0x0ccaa009e) };
const CASTAGNOLI: Constants = Constants { by64: (0x0740eef02, 0x09e4addf8), by16: (0x0f20c0dfe, 0x14cd00bd6) };

#[no_mangle]
pub extern "C" fn rt_crc32_available() -> bool {
    is_x86_feature_detected!("pclmulqdq") && is_x86_feature_detected!("sse4.2")
}

/// 16 bytes that have the same remainder as the `n` bytes at `p`, at least 64 and a multiple of 16, after
/// the state `crc`.
#[target_feature(enable = "pclmulqdq,sse4.2")]
unsafe fn fold(crc: u32, mut p: *const u8, mut n: usize, c: &Constants) -> __m128i {
    // Closures would not have the instructions.
    macro_rules! load {
        ($i:expr) => { _mm_loadu_si128(p.add($i).cast()) };
    }
    macro_rules! next {
        ($x:expr, $k:expr, $y:expr) => { _mm_xor_si128(_mm_xor_si128(_mm_clmulepi64_si128($x, $k, 0), _mm_clmulepi64_si128($x, $k, 0x11)), $y) };
    }
    let (mut a, mut b, mut d, mut e) = (load!(0), load!(16), load!(32), load!(48));
    a = _mm_xor_si128(a, _mm_cvtsi32_si128(crc as i32));
    (p, n) = (p.add(64), n - 64);
    let k = _mm_set_epi64x(c.by64.1, c.by64.0);
    while n >= 64 {
        (a, b, d, e) = (next!(a, k, load!(0)), next!(b, k, load!(16)), next!(d, k, load!(32)), next!(e, k, load!(48)));
        (p, n) = (p.add(64), n - 64);
    }
    let k = _mm_set_epi64x(c.by16.1, c.by16.0);
    let mut y = next!(next!(next!(a, k, b), k, d), k, e);
    while n >= 16 {
        y = next!(y, k, load!(0));
        (p, n) = (p.add(16), n - 16);
    }
    y
}

/// See `fold`.
#[no_mangle]
pub unsafe extern "C" fn rt_crc32_fold(crc: u32, p: *const u8, n: usize, out: *mut [u8; 16]) {
    _mm_storeu_si128(out.cast(), fold(crc, p, n, &IEEE))
}

/// The state after the bytes, not inverted.
#[no_mangle]
pub unsafe extern "C" fn rt_crc32c(crc: u32, p: *const u8, n: usize) -> u32 {
    castagnoli(crc, p, n)
}
#[target_feature(enable = "pclmulqdq,sse4.2")]
unsafe fn castagnoli(crc: u32, mut p: *const u8, mut n: usize) -> u32 {
    let mut crc = crc as u64;
    if n >= 64 {
        let len = n & !15;
        let x = fold(crc as u32, p, len, &CASTAGNOLI);
        crc = _mm_crc32_u64(_mm_crc32_u64(0, _mm_cvtsi128_si64(x) as u64), _mm_extract_epi64(x, 1) as u64);
        (p, n) = (p.add(len), n - len);
    }
    while n >= 8 {
        crc = _mm_crc32_u64(crc, p.cast::<u64>().read_unaligned());
        (p, n) = (p.add(8), n - 8);
    }
    let mut crc = crc as u32;
    while n > 0 {
        crc = _mm_crc32_u8(crc, *p);
        (p, n) = (p.add(1), n - 1);
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrees_with_division() {
        if !rt_crc32_available() {
            return;
        }
        let simple = |poly: u32, mut crc: u32, b: &[u8]| {
            for x in b {
                crc ^= *x as u32;
                (0..8).for_each(|_| crc = (crc >> 1) ^ if crc & 1 != 0 { poly } else { 0 });
            }
            crc
        };
        let b: Vec<u8> = (0..1000u32).map(|i| (i * i / 3) as u8).collect();
        for n in (0..200).chain([511, 512, 999]) {
            assert_eq!(unsafe { rt_crc32c(!7, b.as_ptr(), n) }, simple(0x82f63b78, !7, &b[..n]), "{n}");
            if n >= 64 && n % 16 == 0 {
                let mut x = [0; 16];
                unsafe { rt_crc32_fold(!7, b.as_ptr(), n, &mut x) };
                assert_eq!(simple(0xedb88320, 0, &x), simple(0xedb88320, !7, &b[..n]), "{n}");
            }
        }
    }
}
