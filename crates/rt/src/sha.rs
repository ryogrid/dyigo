//! SHA-256 and SHA-1 with the SHA extensions, where gc has assembly (`blockSHANI` in crypto/internal/fips140/sha256 and
//! crypto/sha1). The overlays of those packages call these for whole blocks of 64 bytes (design/o4/02-crypto-instructions.md).

use std::arch::x86_64::*;

#[no_mangle]
pub extern "C" fn rt_sha_available() -> bool {
    is_x86_feature_detected!("sha") && is_x86_feature_detected!("sse4.1") && is_x86_feature_detected!("ssse3")
}

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
    0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
    0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
    0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
    0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
    0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// The state `h` (a, b, ..., h) after the `n` bytes at `p`, a multiple of 64.
#[no_mangle]
pub unsafe extern "C" fn rt_sha256_blocks(h: *mut [u32; 8], p: *const u8, n: usize) {
    sha256(&mut *h, p, n / 64)
}

#[target_feature(enable = "sha,sse4.1,ssse3")]
unsafe fn sha256(h: &mut [u32; 8], mut p: *const u8, blocks: usize) {
    let mask = _mm_set_epi64x(0x0c0d0e0f08090a0b, 0x0405060700010203);
    // From a,b,c,d / e,f,g,h to the order of the instructions: ABEF and CDGH.
    let abcd = _mm_loadu_si128(h.as_ptr().cast());
    let efgh = _mm_loadu_si128(h.as_ptr().add(4).cast());
    let cdab = _mm_shuffle_epi32(abcd, 0xB1);
    let hgfe = _mm_shuffle_epi32(efgh, 0x1B);
    let mut abef = _mm_alignr_epi8(cdab, hgfe, 8);
    let mut cdgh = _mm_blend_epi16(hgfe, cdab, 0xF0);
    let k = |i: usize| _mm_loadu_si128(K256.as_ptr().add(i).cast());
    for _ in 0..blocks {
        let (abef0, cdgh0) = (abef, cdgh);
        let mut w = [
            _mm_shuffle_epi8(_mm_loadu_si128(p.cast()), mask),
            _mm_shuffle_epi8(_mm_loadu_si128(p.add(16).cast()), mask),
            _mm_shuffle_epi8(_mm_loadu_si128(p.add(32).cast()), mask),
            _mm_shuffle_epi8(_mm_loadu_si128(p.add(48).cast()), mask),
        ];
        for r in 0..16 {
            let m = _mm_add_epi32(w[r % 4], k(4 * r));
            cdgh = _mm_sha256rnds2_epu32(cdgh, abef, m);
            abef = _mm_sha256rnds2_epu32(abef, cdgh, _mm_shuffle_epi32(m, 0x0E));
            if r < 12 {
                // The next words of the schedule: w[r+4] from w[r], w[r+1], w[r+2], w[r+3].
                let (a, b, c, d) = (w[r % 4], w[(r + 1) % 4], w[(r + 2) % 4], w[(r + 3) % 4]);
                let t = _mm_add_epi32(_mm_sha256msg1_epu32(a, b), _mm_alignr_epi8(d, c, 4));
                w[r % 4] = _mm_sha256msg2_epu32(t, d);
            }
        }
        abef = _mm_add_epi32(abef, abef0);
        cdgh = _mm_add_epi32(cdgh, cdgh0);
        p = p.add(64);
    }
    let feba = _mm_shuffle_epi32(abef, 0x1B);
    let dchg = _mm_shuffle_epi32(cdgh, 0xB1);
    let abcd = _mm_blend_epi16(feba, dchg, 0xF0);
    let efgh = _mm_alignr_epi8(dchg, feba, 8);
    _mm_storeu_si128(h.as_mut_ptr().cast(), abcd);
    _mm_storeu_si128(h.as_mut_ptr().add(4).cast(), efgh);
}

/// The state `h` (h0 to h4) after the `n` bytes at `p`, a multiple of 64.
#[no_mangle]
pub unsafe extern "C" fn rt_sha1_blocks(h: *mut [u32; 5], p: *const u8, n: usize) {
    sha1(&mut *h, p, n / 64)
}

#[target_feature(enable = "sha,sse4.1,ssse3")]
unsafe fn sha1(h: &mut [u32; 5], mut p: *const u8, blocks: usize) {
    let mask = _mm_set_epi64x(0x0001020304050607, 0x08090a0b0c0d0e0f);
    let mut abcd = _mm_shuffle_epi32(_mm_loadu_si128(h.as_ptr().cast()), 0x1B);
    let mut e0 = _mm_set_epi32(h[4] as i32, 0, 0, 0);
    for _ in 0..blocks {
        let (abcd_save, e_save) = (abcd, e0);
        let mut w = [
            _mm_shuffle_epi8(_mm_loadu_si128(p.cast()), mask),
            _mm_shuffle_epi8(_mm_loadu_si128(p.add(16).cast()), mask),
            _mm_shuffle_epi8(_mm_loadu_si128(p.add(32).cast()), mask),
            _mm_shuffle_epi8(_mm_loadu_si128(p.add(48).cast()), mask),
        ];
        // 20 groups of 4 rounds. E of a group comes from A of the group before (`sha1nexte`), with the words added.
        e0 = _mm_add_epi32(e0, w[0]);
        let mut prev = abcd;
        abcd = _mm_sha1rnds4_epu32(abcd, e0, 0);
        for g in 1..20 {
            let i = g % 4;
            if g >= 4 {
                // The next words: from those 16, 12, 8 and 4 back.
                let x = _mm_xor_si128(_mm_sha1msg1_epu32(w[i], w[(i + 1) % 4]), w[(i + 2) % 4]);
                w[i] = _mm_sha1msg2_epu32(x, w[(i + 3) % 4]);
            }
            let e = _mm_sha1nexte_epu32(prev, w[i]);
            prev = abcd;
            abcd = match g / 5 {
                0 => _mm_sha1rnds4_epu32(abcd, e, 0),
                1 => _mm_sha1rnds4_epu32(abcd, e, 1),
                2 => _mm_sha1rnds4_epu32(abcd, e, 2),
                _ => _mm_sha1rnds4_epu32(abcd, e, 3),
            };
        }
        e0 = _mm_sha1nexte_epu32(prev, e_save);
        abcd = _mm_add_epi32(abcd, abcd_save);
        p = p.add(64);
    }
    abcd = _mm_shuffle_epi32(abcd, 0x1B);
    _mm_storeu_si128(h.as_mut_ptr().cast(), abcd);
    h[4] = _mm_extract_epi32(e0, 3) as u32;
}
