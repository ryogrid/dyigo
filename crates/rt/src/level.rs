//! The processors that programs are compiled for. Also part of crates/llvm.

/// The levels of x86-64 (GOAMD64) have the numbers 1 to 4.
pub const ZEN3: u8 = 35;

/// Does this processor have the instructions of `level`? Oracle: rt0_go in runtime/asm_amd64.s.
pub fn has(level: u8) -> bool {
    macro_rules! all {
        ($($f:tt)*) => { $(is_x86_feature_detected!($f))&&* };
    }
    match level {
        2 => all!("sse3" "ssse3" "sse4.1" "sse4.2" "popcnt" "cmpxchg16b"),
        3 => has(2) && all!("avx" "avx2" "bmi1" "bmi2" "f16c" "fma" "lzcnt" "movbe"),
        4 => has(3) && all!("avx512f" "avx512bw" "avx512cd" "avx512dq" "avx512vl"),
        // Level 3 and what the library uses for hashes and encryption.
        ZEN3 => has(3) && all!("aes" "pclmulqdq" "vaes" "vpclmulqdq" "sha" "adx"),
        _ => true,
    }
}
