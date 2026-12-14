//! Searching in strings, for overlay/internal/bytealg, with AVX2 if the processor has it, or with functions
//! of libc, which choose the best variant themselves.

use std::arch::x86_64::*;

#[no_mangle]
pub unsafe extern "C" fn rt_index_byte(p: *const u8, n: i64, c: u8) -> i64 {
    if n == 0 {
        return -1;
    }
    let q = libc::memchr(p.cast(), c as i32, n as usize) as usize;
    if q == 0 { -1 } else { (q - p as usize) as i64 }
}

// rt_bcmp(p, q, n): 0 if the memory is equal. Changes no registers but rax, r11 and xmm0 to xmm3: the
// calling convention preserve_most of LLVM, see crates/llvm/src/late.rs.
std::arch::global_asm!(
    ".globl rt_bcmp", ".type rt_bcmp,@function", ".p2align 5",
    "rt_bcmp:",
    "cmp rdx, 16", "jae 3f", "cmp rdx, 8", "jae 2f", "cmp rdx, 4", "jae 1f",
    "test rdx, rdx", "je 9f",
    // 1 to 3: the first, the last and the one in the middle.
    "movzx eax, byte ptr [rdi]", "movzx r11d, byte ptr [rsi]", "sub eax, r11d", "jne 8f",
    "movzx eax, byte ptr [rdi + rdx - 1]", "movzx r11d, byte ptr [rsi + rdx - 1]", "sub eax, r11d", "jne 8f",
    "push rdx", "shr rdx", "movzx eax, byte ptr [rdi + rdx]", "movzx r11d, byte ptr [rsi + rdx]", "pop rdx", "sub eax, r11d", "ret",
    "1:", "mov eax, [rdi]", "xor eax, [rsi]", "mov r11d, [rdi + rdx - 4]", "xor r11d, [rsi + rdx - 4]", "or eax, r11d", "ret",
    "2:", "mov rax, [rdi]", "xor rax, [rsi]", "mov r11, [rdi + rdx - 8]", "xor r11, [rsi + rdx - 8]", "or rax, r11", "setne al", "movzx eax, al", "ret",
    "3:", "cmp rdx, 32", "ja 4f",
    "movdqu xmm0, [rdi]", "movdqu xmm1, [rsi]", "pcmpeqb xmm0, xmm1",
    "movdqu xmm1, [rdi + rdx - 16]", "movdqu xmm2, [rsi + rdx - 16]", "pcmpeqb xmm1, xmm2", "pand xmm0, xmm1",
    "pmovmskb eax, xmm0", "xor eax, 0xffff", "ret",
    // Blocks of 32, the last one may overlap the one before.
    "4:", "lea r11, [rdx - 32]", "neg r11", "push rdi", "push rsi", "sub rdi, r11", "sub rsi, r11",
    "5:",
    "movdqu xmm0, [rdi + r11]", "movdqu xmm1, [rsi + r11]", "pcmpeqb xmm0, xmm1",
    "movdqu xmm2, [rdi + r11 + 16]", "movdqu xmm3, [rsi + r11 + 16]", "pcmpeqb xmm2, xmm3", "pand xmm0, xmm2",
    "pmovmskb eax, xmm0", "xor eax, 0xffff", "jne 7f",
    "add r11, 32", "js 5b",
    "movdqu xmm0, [rdi]", "movdqu xmm1, [rsi]", "pcmpeqb xmm0, xmm1",
    "movdqu xmm2, [rdi + 16]", "movdqu xmm3, [rsi + 16]", "pcmpeqb xmm2, xmm3", "pand xmm0, xmm2",
    "pmovmskb eax, xmm0", "xor eax, 0xffff",
    "7:", "pop rsi", "pop rdi",
    "8:", "ret",
    "9:", "xor eax, eax", "ret",
);
extern "C" {
    pub fn rt_bcmp(p: *const u8, q: *const u8, n: usize) -> i32;
}

#[no_mangle]
pub unsafe extern "C" fn rt_count_byte(p: *const u8, n: i64, c: u8) -> i64 {
    let mut i = 0;
    let count = if n >= 32 && is_x86_feature_detected!("avx2") { count_avx2(p, n as usize, c, &mut i) } else { 0 };
    count + count_sse2(p, n as usize, c, i)
}
/// Counts in whole blocks and leaves the position of the rest in `i`.
#[target_feature(enable = "avx2")]
unsafe fn count_avx2(p: *const u8, n: usize, c: u8, i: &mut usize) -> i64 {
    let (wanted, mut count) = (_mm256_set1_epi8(c as i8), _mm256_setzero_si256());
    while *i + 32 <= n {
        // Up to 255 matches fit in each byte.
        let (mut sums, mut blocks) = (_mm256_setzero_si256(), 0);
        while *i + 32 <= n && blocks < 255 {
            sums = _mm256_sub_epi8(sums, _mm256_cmpeq_epi8(_mm256_loadu_si256(p.add(*i).cast()), wanted));
            *i += 32;
            blocks += 1;
        }
        count = _mm256_add_epi64(count, _mm256_sad_epu8(sums, _mm256_setzero_si256()));
    }
    let s = _mm_add_epi64(_mm256_castsi256_si128(count), _mm256_extracti128_si256(count, 1));
    _mm_cvtsi128_si64(s) + _mm_cvtsi128_si64(_mm_srli_si128(s, 8))
}
unsafe fn count_sse2(p: *const u8, n: usize, c: u8, mut i: usize) -> i64 {
    let mut count = 0;
    let wanted = _mm_set1_epi8(c as i8);
    while i + 16 <= n {
        // Up to 255 matches fit in each byte.
        let (mut sums, mut blocks) = (_mm_setzero_si128(), 0);
        while i + 16 <= n && blocks < 255 {
            sums = _mm_sub_epi8(sums, _mm_cmpeq_epi8(_mm_loadu_si128(p.add(i).cast()), wanted));
            i += 16;
            blocks += 1;
        }
        let s = _mm_sad_epu8(sums, _mm_setzero_si128());
        count += _mm_cvtsi128_si64(s) + _mm_cvtsi128_si64(_mm_srli_si128(s, 8));
    }
    // Eight bytes at a time: 0x80 for each one that is equal.
    const LOW: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    let equal = |p: *const u8| {
        let v = p.cast::<u64>().read_unaligned() ^ (c as u64 * 0x0101_0101_0101_0101);
        !(((v & LOW) + LOW) | v | LOW)
    };
    while i + 8 <= n {
        count += equal(p.add(i)).count_ones() as i64;
        i += 8;
    }
    if i < n && n >= 8 {
        return count + (equal(p.add(n - 8)) >> (64 - 8 * (n - i))).count_ones() as i64;
    }
    while i < n {
        count += (*p.add(i) == c) as i64;
        i += 1;
    }
    count
}

/// The first position of the `m` bytes at `sep`, at least 2: compares with the first and the last
/// of them at 16 positions at a time.
#[no_mangle]
pub unsafe extern "C" fn rt_index(p: *const u8, n: i64, sep: *const u8, m: i64) -> i64 {
    let (n, m, mut i) = (n as usize, m as usize, 0);
    if m > n {
        return -1;
    }
    if n - m >= 31 && is_x86_feature_detected!("avx2") {
        if let Some(at) = index_avx2(p, n, sep, m, &mut i) {
            return at as i64;
        }
    }
    let equal = |i: usize| rt_bcmp(p.add(i), sep, m) == 0;
    let (first, last) = (_mm_set1_epi8(*sep as i8), _mm_set1_epi8(*sep.add(m - 1) as i8));
    while i + m - 1 + 16 <= n {
        let a = _mm_cmpeq_epi8(_mm_loadu_si128(p.add(i).cast()), first);
        let b = _mm_cmpeq_epi8(_mm_loadu_si128(p.add(i + m - 1).cast()), last);
        let mut hits = _mm_movemask_epi8(_mm_and_si128(a, b)) as u32;
        while hits != 0 {
            let at = i + hits.trailing_zeros() as usize;
            if equal(at) {
                return at as i64;
            }
            hits &= hits - 1;
        }
        i += 16;
    }
    if i + m <= n && n - m >= 15 {
        // The last block, which overlaps the one before.
        let from = n - m - 15;
        let a = _mm_cmpeq_epi8(_mm_loadu_si128(p.add(from).cast()), first);
        let b = _mm_cmpeq_epi8(_mm_loadu_si128(p.add(from + m - 1).cast()), last);
        let mut hits = (_mm_movemask_epi8(_mm_and_si128(a, b)) as u32) >> (i - from) << (i - from);
        while hits != 0 {
            let at = from + hits.trailing_zeros() as usize;
            if equal(at) {
                return at as i64;
            }
            hits &= hits - 1;
        }
        return -1;
    }
    while i + m <= n {
        if *p.add(i) == *sep && *p.add(i + m - 1) == *sep.add(m - 1) && equal(i) {
            return i as i64;
        }
        i += 1;
    }
    -1
}

/// Looks at whole blocks and leaves the next position in `i`.
#[target_feature(enable = "avx2")]
unsafe fn index_avx2(p: *const u8, n: usize, sep: *const u8, m: usize, i: &mut usize) -> Option<usize> {
    let (first, last) = (_mm256_set1_epi8(*sep as i8), _mm256_set1_epi8(*sep.add(m - 1) as i8));
    while *i + m - 1 + 32 <= n {
        let a = _mm256_cmpeq_epi8(_mm256_loadu_si256(p.add(*i).cast()), first);
        let b = _mm256_cmpeq_epi8(_mm256_loadu_si256(p.add(*i + m - 1).cast()), last);
        let mut hits = _mm256_movemask_epi8(_mm256_and_si256(a, b)) as u32;
        while hits != 0 {
            let at = *i + hits.trailing_zeros() as usize;
            if rt_bcmp(p.add(at), sep, m) == 0 {
                return Some(at);
            }
            hits &= hits - 1;
        }
        *i += 32;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares() {
        let a: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
        for n in 0..200 {
            let mut b = [&[0][..], &a].concat();
            unsafe {
                assert_eq!(rt_bcmp(a.as_ptr(), b.as_ptr().add(1), n), 0);
                b[n + 1] ^= 1;
                assert_eq!(rt_bcmp(a.as_ptr(), b.as_ptr().add(1), n), 0);
                for i in 0..n {
                    b[i + 1] ^= 64;
                    assert_ne!(rt_bcmp(a.as_ptr(), b.as_ptr().add(1), n), 0, "{n} {i}");
                    b[i + 1] ^= 64;
                }
            }
        }
    }

    #[test]
    fn agrees_with_simple_search() {
        let s: Vec<u8> = (0..700u32).map(|i| b'a' + (i * i / 7 % 3) as u8).collect();
        for n in [0, 1, 15, 16, 17, 31, 32, 33, 63, 65, 100, 700] {
            let h = &s[..n];
            unsafe {
                assert_eq!(rt_count_byte(h.as_ptr(), n as i64, b'b'), h.iter().filter(|c| **c == b'b').count() as i64);
                assert_eq!(rt_index_byte(h.as_ptr(), n as i64, b'c'), h.iter().position(|c| *c == b'c').map_or(-1, |i| i as i64));
                for (at, m) in [(0, 2), (5, 3), (90, 10), (600, 31), (690, 10), (3, 16), (13, 3), (14, 2), (61, 2)] {
                    let sep = &s[at..at + m];
                    let want = h.windows(m).position(|w| w == sep).map_or(-1, |i| i as i64);
                    assert_eq!(rt_index(h.as_ptr(), n as i64, sep.as_ptr(), m as i64), want, "{n} {at} {m}");
                }
            }
        }
    }
}
