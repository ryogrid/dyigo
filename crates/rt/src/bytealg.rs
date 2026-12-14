//! Searching in strings, for overlay/internal/bytealg. Only SSE2, which all x86-64 processors
//! have, or functions of libc, which choose the best variant themselves.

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
    let (n, mut i, mut count) = (n as usize, 0, 0);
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
    let equal = |i: usize| libc::memcmp(p.add(i).cast(), sep.cast(), m) == 0;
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
    while i + m <= n {
        if *p.add(i) == *sep && equal(i) {
            return i as i64;
        }
        i += 1;
    }
    -1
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
        for n in [0, 1, 15, 16, 17, 31, 33, 100, 700] {
            let h = &s[..n];
            unsafe {
                assert_eq!(rt_count_byte(h.as_ptr(), n as i64, b'b'), h.iter().filter(|c| **c == b'b').count() as i64);
                assert_eq!(rt_index_byte(h.as_ptr(), n as i64, b'c'), h.iter().position(|c| *c == b'c').map_or(-1, |i| i as i64));
                for (at, m) in [(0, 2), (5, 3), (90, 10), (600, 31), (690, 10), (3, 16)] {
                    let sep = &s[at..at + m];
                    let want = h.windows(m).position(|w| w == sep).map_or(-1, |i| i as i64);
                    assert_eq!(rt_index(h.as_ptr(), n as i64, sep.as_ptr(), m as i64), want, "{n} {at} {m}");
                }
            }
        }
    }
}
