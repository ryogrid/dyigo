//! CRC-32 with the instructions of the processor, for overlay/hash/crc32. Algorithm: Gopal et al., "Fast CRC
//! Computation for Generic Polynomials Using PCLMULQDQ Instruction", Intel 2009, as in crc32_amd64.s.

use std::arch::x86_64::*;

/// x^(8n+32) and x^(8n-32) modulo the polynomial, reflected, for folding by n bytes: what the two halves
/// of a vector are multiplied with.
struct Constants {
    by128: (i64, i64),
    by64: (i64, i64),
    by32: (i64, i64),
    by16: (i64, i64),
}
const IEEE: Constants = Constants::new(0x04c11db7);
const CASTAGNOLI: Constants = Constants::new(0x1edc6f41);

impl Constants {
    const fn new(poly: u32) -> Constants {
        const fn power(poly: u32, n: u32) -> i64 {
            let (mut x, mut i) = (1u32, 0);
            while i < n {
                x = (x << 1) ^ if x >> 31 != 0 { poly } else { 0 };
                i += 1;
            }
            (x.reverse_bits() as i64) << 1
        }
        const fn pair(poly: u32, n: u32) -> (i64, i64) {
            (power(poly, 8 * n + 32), power(poly, 8 * n - 32))
        }
        Constants { by128: pair(poly, 128), by64: pair(poly, 64), by32: pair(poly, 32), by16: pair(poly, 16) }
    }
}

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

/// The same for at least 128 bytes, with vectors of 32.
#[target_feature(enable = "avx2,pclmulqdq,vpclmulqdq,sse4.2")]
unsafe fn fold_wide(crc: u32, mut p: *const u8, mut n: usize, c: &Constants) -> __m128i {
    macro_rules! load {
        ($i:expr) => { _mm256_loadu_si256(p.add($i).cast()) };
    }
    macro_rules! next {
        ($x:expr, $k:expr, $y:expr) => { _mm256_xor_si256(_mm256_xor_si256(_mm256_clmulepi64_epi128($x, $k, 0), _mm256_clmulepi64_epi128($x, $k, 0x11)), $y) };
    }
    let k = |k: (i64, i64)| _mm256_set_epi64x(k.1, k.0, k.1, k.0);
    let (mut a, mut b, mut d, mut e) = (load!(0), load!(32), load!(64), load!(96));
    a = _mm256_xor_si256(a, _mm256_zextsi128_si256(_mm_cvtsi32_si128(crc as i32)));
    (p, n) = (p.add(128), n - 128);
    let far = k(c.by128);
    while n >= 128 {
        (a, b, d, e) = (next!(a, far, load!(0)), next!(b, far, load!(32)), next!(d, far, load!(64)), next!(e, far, load!(96)));
        (p, n) = (p.add(128), n - 128);
    }
    let near = k(c.by32);
    let mut y = next!(next!(next!(a, near, b), near, d), near, e);
    while n >= 32 {
        y = next!(y, near, load!(0));
        (p, n) = (p.add(32), n - 32);
    }
    let k = _mm_set_epi64x(c.by16.1, c.by16.0);
    let x = _mm256_castsi256_si128(y);
    let mut y = _mm_xor_si128(_mm_xor_si128(_mm_clmulepi64_si128(x, k, 0), _mm_clmulepi64_si128(x, k, 0x11)), _mm256_extracti128_si256(y, 1));
    if n >= 16 {
        y = _mm_xor_si128(_mm_xor_si128(_mm_clmulepi64_si128(y, k, 0), _mm_clmulepi64_si128(y, k, 0x11)), _mm_loadu_si128(p.cast()));
    }
    y
}
unsafe fn fold_best(crc: u32, p: *const u8, n: usize, c: &Constants) -> __m128i {
    if n >= 256 && is_x86_feature_detected!("vpclmulqdq") && is_x86_feature_detected!("avx2") { fold_wide(crc, p, n, c) } else { fold(crc, p, n, c) }
}

/// See `fold`.
#[no_mangle]
pub unsafe extern "C" fn rt_crc32_fold(crc: u32, p: *const u8, n: usize, out: *mut [u8; 16]) {
    _mm_storeu_si128(out.cast(), fold_best(crc, p, n, &IEEE))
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
        let x = fold_best(crc as u32, p, len, &CASTAGNOLI);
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
        assert_eq!((IEEE.by64, IEEE.by16), ((0x154442bd4, 0x1c6e41596), (0x1751997d0, 0x0ccaa009e))); // those of the oracle
        for n in (0..700).chain([511, 512, 999]) {
            assert_eq!(unsafe { rt_crc32c(!7, b.as_ptr(), n) }, simple(0x82f63b78, !7, &b[..n]), "{n}");
            if n >= 64 && n % 16 == 0 {
                let mut x = [0; 16];
                unsafe { rt_crc32_fold(!7, b.as_ptr(), n, &mut x) };
                assert_eq!(simple(0xedb88320, 0, &x), simple(0xedb88320, !7, &b[..n]), "{n}");
            }
        }
    }
}
