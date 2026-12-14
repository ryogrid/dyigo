//! The block function of internal/chacha8rand, where the oracle has assembly: four blocks of ChaCha8 at
//! once, one in each lane. Oracle: chacha8_generic.go, chacha8_amd64.s.

use core::arch::x86_64::*;

/// `seed` has 4 words of 64 bits, `out` 32.
#[no_mangle]
pub unsafe extern "C" fn rt_chacha8_block(seed: *const u32, out: *mut u8, counter: u32) {
    let all = |x: u32| _mm_set1_epi32(x as i32);
    macro_rules! rotate {
        ($x:expr, $n:literal) => {
            $x = _mm_or_si128(_mm_slli_epi32::<$n>($x), _mm_srli_epi32::<{ 32 - $n }>($x))
        };
    }
    let mut b = [_mm_setzero_si128(); 16];
    for (i, c) in [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574].into_iter().enumerate() {
        b[i] = all(c);
    }
    for i in 0..8 {
        b[4 + i] = all(seed.add(i).read());
    }
    b[12] = _mm_add_epi32(all(counter), _mm_set_epi32(3, 2, 1, 0));
    let key = b;
    macro_rules! quarter {
        ($a:literal, $b:literal, $c:literal, $d:literal) => {
            b[$a] = _mm_add_epi32(b[$a], b[$b]);
            b[$d] = _mm_xor_si128(b[$d], b[$a]);
            rotate!(b[$d], 16);
            b[$c] = _mm_add_epi32(b[$c], b[$d]);
            b[$b] = _mm_xor_si128(b[$b], b[$c]);
            rotate!(b[$b], 12);
            b[$a] = _mm_add_epi32(b[$a], b[$b]);
            b[$d] = _mm_xor_si128(b[$d], b[$a]);
            rotate!(b[$d], 8);
            b[$c] = _mm_add_epi32(b[$c], b[$d]);
            b[$b] = _mm_xor_si128(b[$b], b[$c]);
            rotate!(b[$b], 7);
        };
    }
    for _ in 0..4 {
        quarter!(0, 4, 8, 12);
        quarter!(1, 5, 9, 13);
        quarter!(2, 6, 10, 14);
        quarter!(3, 7, 11, 15);
        quarter!(0, 5, 10, 15);
        quarter!(1, 6, 11, 12);
        quarter!(2, 7, 8, 13);
        quarter!(3, 4, 9, 14);
    }
    for i in 0..16 {
        // Only the key is added back.
        let x = if (4..12).contains(&i) { _mm_add_epi32(b[i], key[i]) } else { b[i] };
        _mm_storeu_si128(out.cast::<__m128i>().add(i), x);
    }
}
