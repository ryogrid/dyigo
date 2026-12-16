//! Copies of 2 KiB and more (`runtime.memmove` in crates/emit/src/intrinsics.ll). glibc's memmove copies them forward with
//! `rep movsb`, which on AMD Zen 3 runs at 4 GB/s instead of 65 when the destination is 1 to 31 bytes past the source modulo 64,
//! as slices of pointers often are (biogo-igor in analysis/perf). gc's own memmove has loops of vector registers; this is one.

use std::arch::x86_64::*;
use std::sync::atomic::{AtomicU8, Ordering};

/// 0 unknown, 1 with AVX2, 2 without.
static AVX2: AtomicU8 = AtomicU8::new(0);

/// Copies `n` bytes from `s` to `d`; the areas can overlap.
#[no_mangle]
pub unsafe extern "C" fn rt_memmove(d: *mut u8, s: *const u8, n: usize) {
    let mut a = AVX2.load(Ordering::Relaxed);
    if a == 0 {
        a = if is_x86_feature_detected!("avx2") { 1 } else { 2 };
        AVX2.store(a, Ordering::Relaxed);
    }
    // Forward unless the destination starts inside the source; backward copies of glibc do not use `rep movsb`.
    // glibc uses `rep movsb` from 2112 bytes up to the size of the L2 cache (512 KiB on Zen 3), and is faster above.
    if a == 1 && (256..512 << 10).contains(&n) && (d as usize).wrapping_sub(s as usize) >= n {
        forward(d, s, n);
    } else {
        libc::memmove(d.cast(), s.cast(), n);
    }
}

/// The last 128 bytes and the first 32 are loaded first and stored last, so the stores of the loop can be aligned; with a
/// destination before the source, the loop reads each byte before it is overwritten.
#[target_feature(enable = "avx2")]
unsafe fn forward(d: *mut u8, s: *const u8, n: usize) {
    let l = |p: *const u8| _mm256_loadu_si256(p.cast());
    let (t0, t1, t2, t3) = (l(s.add(n - 128)), l(s.add(n - 96)), l(s.add(n - 64)), l(s.add(n - 32)));
    let h = l(s);
    let a = 32 - (d as usize & 31);
    let (mut dd, mut ss, mut m) = (d.add(a), s.add(a), n - a);
    while m > 128 {
        let (x0, x1, x2, x3) = (l(ss), l(ss.add(32)), l(ss.add(64)), l(ss.add(96)));
        _mm256_store_si256(dd.cast(), x0);
        _mm256_store_si256(dd.add(32).cast(), x1);
        _mm256_store_si256(dd.add(64).cast(), x2);
        _mm256_store_si256(dd.add(96).cast(), x3);
        (dd, ss, m) = (dd.add(128), ss.add(128), m - 128);
    }
    _mm256_storeu_si256(d.cast(), h);
    _mm256_storeu_si256(d.add(n - 128).cast(), t0);
    _mm256_storeu_si256(d.add(n - 96).cast(), t1);
    _mm256_storeu_si256(d.add(n - 64).cast(), t2);
    _mm256_storeu_si256(d.add(n - 32).cast(), t3);
}

#[cfg(test)]
mod tests {
    #[test]
    fn overlaps() {
        let x: Vec<u8> = (0..10000u32).map(|i| (i * 7) as u8).collect();
        for len in (0..5000).step_by(37) {
            for o in 0..70 {
                for back in [false, true] {
                    let (mut y, mut r) = (x.clone(), x.clone());
                    let (d, s) = if back { (0, o) } else { (o, 0) };
                    unsafe { super::rt_memmove(y.as_mut_ptr().add(d), y.as_ptr().add(s), len) };
                    r.copy_within(s..s + len, d);
                    assert!(y == r, "len {len} offset {o} back {back}");
                }
            }
        }
    }
}
