//! AES with AES-NI, CTR, and GCM with PCLMULQDQ, where gc has assembly (crypto/internal/fips140/aes and aes/gcm). The overlays of
//! those packages call these (design/o4/02b-aes-gcm.md). Pointers are raw: destinations may be the sources.

use std::arch::x86_64::*;

#[no_mangle]
pub extern "C" fn rt_aes_available() -> bool {
    is_x86_feature_detected!("aes") && is_x86_feature_detected!("pclmulqdq") && is_x86_feature_detected!("sse4.1") && is_x86_feature_detected!("ssse3")
}

/// The round keys of `nr` rounds (10, 12 or 14) for the key at `key`, in the layout of gc's assembly: `enc` the keys in order, `dec`
/// those of the equivalent inverse cipher (`aesimc`), in reverse order. Each holds `nr + 1` keys of 16 bytes.
#[no_mangle]
pub unsafe extern "C" fn rt_aes_expand(nr: isize, key: *const u8, enc: *mut u8, dec: *mut u8) {
    expand(nr as usize, key, enc, dec)
}

/// SubWord, by the S-box of the processor: `aeskeygenassist` substitutes the word in lane 1 into lane 0.
#[target_feature(enable = "aes,sse4.1,ssse3")]
#[inline]
unsafe fn sub(x: u32) -> u32 {
    _mm_cvtsi128_si32(_mm_aeskeygenassist_si128(_mm_set_epi32(0, 0, x as i32, 0), 0)) as u32
}

#[target_feature(enable = "aes,sse4.1,ssse3")]
unsafe fn expand(nr: usize, key: *const u8, enc: *mut u8, dec: *mut u8) {
    const RCON: [u32; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];
    let nk = nr - 6;
    let total = 4 * (nr + 1);
    let mut w = [0u32; 60];
    for i in 0..nk {
        w[i] = u32::from_le_bytes(*key.add(4 * i).cast::<[u8; 4]>());
    }
    for i in nk..total {
        let mut t = w[i - 1];
        if i % nk == 0 {
            t = sub(t.rotate_right(8)) ^ RCON[i / nk - 1];
        } else if nk > 6 && i % nk == 4 {
            t = sub(t);
        }
        w[i] = w[i - nk] ^ t;
    }
    let k = |r: usize| _mm_loadu_si128(w.as_ptr().add(4 * r).cast());
    for r in 0..=nr {
        _mm_storeu_si128(enc.add(16 * r).cast(), k(r));
        let d = if r == 0 || r == nr { k(nr - r) } else { _mm_aesimc_si128(k(nr - r)) };
        _mm_storeu_si128(dec.add(16 * r).cast(), d);
    }
}

#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn encrypt(nr: usize, k: *const u8, mut x: __m128i) -> __m128i {
    x = _mm_xor_si128(x, _mm_loadu_si128(k.cast()));
    for r in 1..nr {
        x = _mm_aesenc_si128(x, _mm_loadu_si128(k.add(16 * r).cast()));
    }
    _mm_aesenclast_si128(x, _mm_loadu_si128(k.add(16 * nr).cast()))
}

/// The first `n` of eight blocks, interleaved round by round, which keeps the units of the processor busy.
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn encrypt_many(nr: usize, k: *const u8, x: &mut [__m128i; 8], n: usize) {
    let key = |r: usize| _mm_loadu_si128(k.add(16 * r).cast());
    if n == 8 {
        let k0 = key(0);
        for b in x.iter_mut() {
            *b = _mm_xor_si128(*b, k0);
        }
        for r in 1..nr {
            let kr = key(r);
            for b in x.iter_mut() {
                *b = _mm_aesenc_si128(*b, kr);
            }
        }
        let kl = key(nr);
        for b in x.iter_mut() {
            *b = _mm_aesenclast_si128(*b, kl);
        }
    } else {
        for b in x.iter_mut().take(n) {
            *b = encrypt(nr, k, *b);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_aes_encrypt(nr: isize, enc: *const u8, dst: *mut u8, src: *const u8) {
    encrypt_block(nr as usize, enc, dst, src)
}
#[target_feature(enable = "aes,sse4.1,ssse3")]
unsafe fn encrypt_block(nr: usize, enc: *const u8, dst: *mut u8, src: *const u8) {
    _mm_storeu_si128(dst.cast(), encrypt(nr, enc, _mm_loadu_si128(src.cast())));
}

#[no_mangle]
pub unsafe extern "C" fn rt_aes_decrypt(nr: isize, dec: *const u8, dst: *mut u8, src: *const u8) {
    decrypt_block(nr as usize, dec, dst, src)
}
#[target_feature(enable = "aes,sse4.1,ssse3")]
unsafe fn decrypt_block(nr: usize, dec: *const u8, dst: *mut u8, src: *const u8) {
    let mut x = _mm_xor_si128(_mm_loadu_si128(src.cast()), _mm_loadu_si128(dec.cast()));
    for r in 1..nr {
        x = _mm_aesdec_si128(x, _mm_loadu_si128(dec.add(16 * r).cast()));
    }
    x = _mm_aesdeclast_si128(x, _mm_loadu_si128(dec.add(16 * nr).cast()));
    _mm_storeu_si128(dst.cast(), x);
}

/// `n` (at most 8) blocks of CTR: the counters `ivhi:ivlo` + i, big-endian with carries over 128 bits, as gc's `ctrBlocks*Asm`.
#[no_mangle]
pub unsafe extern "C" fn rt_aes_ctr(nr: isize, enc: *const u8, dst: *mut u8, src: *const u8, n: isize, ivlo: u64, ivhi: u64) {
    ctr(nr as usize, enc, dst, src, n as usize, ivlo, ivhi)
}
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
unsafe fn ctr(nr: usize, enc: *const u8, dst: *mut u8, src: *const u8, n: usize, mut ivlo: u64, mut ivhi: u64) {
    let mut out = [_mm_setzero_si128(); 8];
    for b in out.iter_mut().take(n) {
        *b = _mm_set_epi64x(ivlo.swap_bytes() as i64, ivhi.swap_bytes() as i64);
        (ivlo, ivhi) = match ivlo.checked_add(1) {
            Some(l) => (l, ivhi),
            None => (0, ivhi.wrapping_add(1)),
        };
    }
    encrypt_many(nr, enc, &mut out, n);
    // All of the source before any of the destination: they may overlap.
    for (i, b) in out.iter_mut().take(n).enumerate() {
        *b = _mm_xor_si128(*b, _mm_loadu_si128(src.add(16 * i).cast()));
    }
    for (i, b) in out.iter().take(n).enumerate() {
        _mm_storeu_si128(dst.add(16 * i).cast(), *b);
    }
}

// ---- GCM. Values of GF(2^128) are kept with their bytes reversed, as in Intel's white paper on GCM with PCLMULQDQ.

#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn bswap(x: __m128i) -> __m128i {
    _mm_shuffle_epi8(x, _mm_set_epi8(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15))
}

/// The product of `a` and `b` without reduction, as two halves.
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn mul(a: __m128i, b: __m128i) -> (__m128i, __m128i) {
    let lo = _mm_clmulepi64_si128(a, b, 0x00);
    let hi = _mm_clmulepi64_si128(a, b, 0x11);
    let mid = _mm_xor_si128(_mm_clmulepi64_si128(a, b, 0x10), _mm_clmulepi64_si128(a, b, 0x01));
    (_mm_xor_si128(lo, _mm_slli_si128(mid, 8)), _mm_xor_si128(hi, _mm_srli_si128(mid, 8)))
}

/// The reduction of a product modulo the polynomial of GCM, for bit-reflected values (Intel's white paper, algorithm 5).
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn reduce(lo: __m128i, hi: __m128i) -> __m128i {
    // Shift the 256 bits left by one.
    let c7 = _mm_srli_epi32(lo, 31);
    let c8 = _mm_srli_epi32(hi, 31);
    let mut l = _mm_slli_epi32(lo, 1);
    let mut h = _mm_slli_epi32(hi, 1);
    let c9 = _mm_srli_si128(c7, 12);
    l = _mm_or_si128(l, _mm_slli_si128(c7, 4));
    h = _mm_or_si128(_mm_or_si128(h, _mm_slli_si128(c8, 4)), c9);
    // First phase.
    let t = _mm_xor_si128(_mm_xor_si128(_mm_slli_epi32(l, 31), _mm_slli_epi32(l, 30)), _mm_slli_epi32(l, 25));
    let t8 = _mm_srli_si128(t, 4);
    l = _mm_xor_si128(l, _mm_slli_si128(t, 12));
    // Second phase.
    let mut s = _mm_xor_si128(_mm_xor_si128(_mm_srli_epi32(l, 1), _mm_srli_epi32(l, 2)), _mm_srli_epi32(l, 7));
    s = _mm_xor_si128(s, t8);
    l = _mm_xor_si128(l, s);
    _mm_xor_si128(h, l)
}

#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn gfmul(a: __m128i, b: __m128i) -> __m128i {
    let (lo, hi) = mul(a, b);
    reduce(lo, hi)
}

/// The table of a key: H, H^2, ..., H^8, 16 bytes each, then the xors of their halves, 8 bytes each (192 of the 256 bytes).
#[no_mangle]
pub unsafe extern "C" fn rt_gcm_init(table: *mut u8, nr: isize, enc: *const u8) {
    gcm_init(table, nr as usize, enc)
}
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
unsafe fn gcm_init(table: *mut u8, nr: usize, enc: *const u8) {
    let h = bswap(encrypt(nr, enc, _mm_setzero_si128()));
    let mut p = h;
    for i in 0..8 {
        _mm_storeu_si128(table.add(16 * i).cast(), p);
        // The xor of its halves, for Karatsuba's multiplication.
        _mm_storel_epi64(table.add(128 + 8 * i).cast(), _mm_xor_si128(p, _mm_srli_si128(p, 8)));
        p = gfmul(p, h);
    }
}

#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn power(table: *const u8, i: usize) -> __m128i {
    _mm_loadu_si128(table.add(16 * (i - 1)).cast())
}

/// The product of `a` and H^i without reduction, by Karatsuba: three multiplications.
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn mul_power(a: __m128i, table: *const u8, i: usize) -> (__m128i, __m128i, __m128i) {
    let b = power(table, i);
    let bk = _mm_loadl_epi64(table.add(128 + 8 * (i - 1)).cast());
    let lo = _mm_clmulepi64_si128(a, b, 0x00);
    let hi = _mm_clmulepi64_si128(a, b, 0x11);
    let ak = _mm_xor_si128(a, _mm_srli_si128(a, 8));
    (lo, hi, _mm_clmulepi64_si128(ak, bk, 0x00))
}

/// T after the blocks `x` (reversed), 8 at a time with one reduction, then one by one.
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn ghash(table: *const u8, mut t: __m128i, x: &[__m128i]) -> __m128i {
    let mut x = x;
    while x.len() >= 8 {
        let (mut lo, mut hi, mut mid) = mul_power(_mm_xor_si128(t, x[0]), table, 8);
        for (i, b) in x[1..8].iter().enumerate() {
            let (l, h, m) = mul_power(*b, table, 7 - i);
            lo = _mm_xor_si128(lo, l);
            hi = _mm_xor_si128(hi, h);
            mid = _mm_xor_si128(mid, m);
        }
        // The middle term of Karatsuba: (a1^a0)(b1^b0) ^ lo ^ hi.
        mid = _mm_xor_si128(mid, _mm_xor_si128(lo, hi));
        t = reduce(_mm_xor_si128(lo, _mm_slli_si128(mid, 8)), _mm_xor_si128(hi, _mm_srli_si128(mid, 8)));
        x = &x[8..];
    }
    for b in x {
        t = gfmul(_mm_xor_si128(t, *b), power(table, 1));
    }
    t
}

/// A block of at most 16 bytes, padded with zeros.
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
#[inline]
unsafe fn partial(p: *const u8, n: usize) -> __m128i {
    let mut buf = [0u8; 16];
    std::ptr::copy_nonoverlapping(p, buf.as_mut_ptr(), n);
    _mm_loadu_si128(buf.as_ptr().cast())
}

/// T (in the representation of these functions) after the `n` bytes at `p`; all but the last call of a message have a multiple of 16.
#[no_mangle]
pub unsafe extern "C" fn rt_gcm_data(table: *const u8, p: *const u8, n: isize, t: *mut u8) {
    gcm_data(table, p, n as usize, t)
}
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
unsafe fn gcm_data(table: *const u8, p: *const u8, n: usize, t: *mut u8) {
    let mut acc = _mm_loadu_si128(t.cast());
    let mut blocks = [_mm_setzero_si128(); 8];
    let mut off = 0;
    while off < n {
        let mut k = 0;
        while k < 8 && off < n {
            let len = (n - off).min(16);
            let b = if len == 16 { _mm_loadu_si128(p.add(off).cast()) } else { partial(p.add(off), len) };
            blocks[k] = bswap(b);
            (k, off) = (k + 1, off + len);
        }
        acc = ghash(table, acc, &blocks[..k]);
    }
    _mm_storeu_si128(t.cast(), acc);
}

/// CTR with the 32-bit counter of GCM starting after `ctr` (which is advanced by the blocks), and the GHASH of the ciphertext into T.
/// `seal` chooses the direction.
#[no_mangle]
pub unsafe extern "C" fn rt_gcm_crypt(table: *const u8, dst: *mut u8, src: *const u8, n: isize, ctr: *mut u8, t: *mut u8, nr: isize, enc: *const u8, seal: bool) {
    gcm_crypt(table, dst, src, n as usize, ctr, t, nr as usize, enc, seal)
}
#[allow(clippy::too_many_arguments)]
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
unsafe fn gcm_crypt(table: *const u8, dst: *mut u8, src: *const u8, n: usize, ctr: *mut u8, t: *mut u8, nr: usize, enc: *const u8, seal: bool) {
    let mut acc = _mm_loadu_si128(t.cast());
    let c0 = _mm_loadu_si128(ctr.cast());
    let mut count = u32::from_be_bytes(*ctr.add(12).cast::<[u8; 4]>());
    let counter = |i: u32| _mm_insert_epi32(c0, i.to_be() as i32, 3);
    let mut off = 0;
    let mut keys = [_mm_setzero_si128(); 8];
    // The hash of a group of blocks is done while the next group is encrypted, so that both kinds of units work.
    let (mut pending, mut waiting) = ([_mm_setzero_si128(); 8], 0);
    while off < n {
        let k = (n - off).div_ceil(16).min(8);
        for (i, b) in keys.iter_mut().take(k).enumerate() {
            *b = counter(count.wrapping_add(1 + i as u32));
        }
        encrypt_many(nr, enc, &mut keys, k);
        acc = ghash(table, acc, &pending[..waiting]);
        for i in 0..k {
            let len = (n - off).min(16);
            let full = len == 16;
            let input = if full { _mm_loadu_si128(src.add(off).cast()) } else { partial(src.add(off), len) };
            let mut out = _mm_xor_si128(input, keys[i]);
            if !full {
                // Only the bytes of the message count, for the hash as well.
                let mut buf = [0u8; 16];
                _mm_storeu_si128(buf.as_mut_ptr().cast(), out);
                buf[len..].fill(0);
                out = _mm_loadu_si128(buf.as_ptr().cast());
                std::ptr::copy_nonoverlapping(buf.as_ptr(), dst.add(off), len);
            } else {
                _mm_storeu_si128(dst.add(off).cast(), out);
            }
            pending[i] = bswap(if seal { out } else { input });
            off += len;
        }
        waiting = k;
        count = count.wrapping_add(k as u32);
    }
    acc = ghash(table, acc, &pending[..waiting]);
    _mm_storeu_si128(t.cast(), acc);
    *ctr.add(12).cast::<[u8; 4]>() = count.to_be_bytes();
}

/// The tag: the lengths in bits hashed into T, then the bytes in order, xored with `mask`, into `t`.
#[no_mangle]
pub unsafe extern "C" fn rt_gcm_finish(table: *const u8, mask: *const u8, t: *mut u8, plen: u64, dlen: u64) {
    gcm_finish(table, mask, t, plen, dlen)
}
#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]
unsafe fn gcm_finish(table: *const u8, mask: *const u8, t: *mut u8, plen: u64, dlen: u64) {
    // len(A) || len(C), big-endian; reversed that is (len(C), len(A)) as little-endian words.
    let lens = _mm_set_epi64x((dlen * 8) as i64, (plen * 8) as i64);
    let acc = gfmul(_mm_xor_si128(_mm_loadu_si128(t.cast()), lens), power(table, 1));
    let tag = _mm_xor_si128(bswap(acc), _mm_loadu_si128(mask.cast()));
    _mm_storeu_si128(t.cast(), tag);
}
