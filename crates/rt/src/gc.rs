//! What the collector needs of this library. The allocator and the collector themselves are the official
//! Go files, compiled like the rest of package runtime; see overlay/runtime/gc_dyigo.go and
//! design/04-runtime.md.

use crate::runtime2::*;
use crate::types::Pair;
use std::ptr::{addr_of, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};

/// type writeBarrier of mgc.go. Generated code tests the first four bytes before it stores pointers.
#[repr(C)]
pub struct WriteBarrier {
    enabled: AtomicU32,
    _align: u64,
}
#[no_mangle]
pub static rt_write_barrier: WriteBarrier = WriteBarrier { enabled: AtomicU32::new(0), _align: 0 };
/// gcBlackenEnabled of mgc.go: mark workers and assists may run.
#[no_mangle]
pub static rt_gc_blacken_enabled: AtomicU32 = AtomicU32::new(0);
pub fn blacken_enabled() -> bool {
    rt_gc_blacken_enabled.load(SeqCst) != 0
}

/// Semaphores of proc.go. `rt_gcsema` is held during a collection, `rt_worldsema` by whoever stops the
/// world.
#[no_mangle]
pub static mut rt_gcsema: u32 = 1;
#[no_mangle]
pub static mut rt_worldsema: u32 = 1;

/// The address of all zero-size objects.
#[no_mangle]
pub static mut rt_zerobase: u64 = 0;

/// The write barrier for pointers that this library stores where the collector finds them. Not
/// needed for null.
pub unsafe fn shade(p: *const u8) {
    if rt_write_barrier.enabled.load(Relaxed) != 0 && !p.is_null() {
        rt_gcwb1(p);
    }
}
extern "C" {
    fn rt_gcwb1(p: *const u8);
}
unsafe extern "C" fn flush() {
    (crate::program().hooks.wb_flush)()
}
/// Has the processor registers of more than 16 bytes, which generated code may use?
static WIDE: AtomicBool = AtomicBool::new(false);
pub fn init() {
    WIDE.store(std::is_x86_feature_detected!("avx"), Relaxed);
}

// rt_gcwb1(new) appends a pointer to the write barrier buffer of the P (type wbBuf of mwbbuf.go),
// rt_gcwb2(slot, new) also what the slot contains. They flush the buffer first if it is full, and preserve all
// registers but r11.
// Oracle: gcWriteBarrier in asm_amd64.s.
std::arch::global_asm!(
    ".macro GCWB name, n",
    ".globl \\name", ".type \\name,@function",
    "\\name:",
    "push rax",
    "2:",
    "mov r11, fs:[rt_tls_g@TPOFF]", "mov r11, [r11 + {m}]", "mov r11, [r11 + {p}]",
    "mov rax, [r11 + {next}]", "add rax, 8 * \\n", "cmp rax, [r11 + {end}]", "ja 3f",
    "mov [r11 + {next}], rax",
    ".if \\n > 1", "mov [rax - 16], rsi", "mov r11, [rdi]", "mov [rax - 8], r11", ".else", "mov [rax - 8], rdi", ".endif",
    "pop rax", "ret",
    "3:", "call rt_gcwb_flush", "jmp 2b",
    ".endm",
    "GCWB rt_gcwb1, 1",
    "GCWB rt_gcwb2, 2",

    ".type rt_gcwb_flush,@function",
    "rt_gcwb_flush:",
    "push rbp", "mov rbp, rsp",
    "push rcx", "push rdx", "push rsi", "push rdi", "push r8", "push r9", "push r10", "push rbx",
    "cmp byte ptr [rip + {wide}], 0", "jne 4f",
    "sub rsp, 256", "and rsp, -16",
    "movups [rsp], xmm0", "movups [rsp+16], xmm1", "movups [rsp+32], xmm2", "movups [rsp+48], xmm3",
    "movups [rsp+64], xmm4", "movups [rsp+80], xmm5", "movups [rsp+96], xmm6", "movups [rsp+112], xmm7",
    "movups [rsp+128], xmm8", "movups [rsp+144], xmm9", "movups [rsp+160], xmm10", "movups [rsp+176], xmm11",
    "movups [rsp+192], xmm12", "movups [rsp+208], xmm13", "movups [rsp+224], xmm14", "movups [rsp+240], xmm15",
    "call {flush}",
    "movups xmm0, [rsp]", "movups xmm1, [rsp+16]", "movups xmm2, [rsp+32]", "movups xmm3, [rsp+48]",
    "movups xmm4, [rsp+64]", "movups xmm5, [rsp+80]", "movups xmm6, [rsp+96]", "movups xmm7, [rsp+112]",
    "movups xmm8, [rsp+128]", "movups xmm9, [rsp+144]", "movups xmm10, [rsp+160]", "movups xmm11, [rsp+176]",
    "movups xmm12, [rsp+192]", "movups xmm13, [rsp+208]", "movups xmm14, [rsp+224]", "movups xmm15, [rsp+240]",
    "5:", "lea rsp, [rbp - 64]",
    "pop rbx", "pop r10", "pop r9", "pop r8", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbp", "ret",
    // All vector and mask registers, in the standard format. The header has to be zero.
    "4:", "sub rsp, 2688", "and rsp, -64",
    "xor eax, eax", "mov [rsp+512], rax", "mov [rsp+520], rax", "mov [rsp+528], rax", "mov [rsp+536], rax", "mov [rsp+544], rax",
    "mov [rsp+552], rax", "mov [rsp+560], rax", "mov [rsp+568], rax",
    "mov eax, 0xe6", "xor edx, edx", "xsave [rsp]",
    "call {flush}",
    "mov eax, 0xe6", "xor edx, edx", "xrstor [rsp]", "jmp 5b",
    m = const std::mem::offset_of!(G, m), p = const std::mem::offset_of!(M, p),
    next = const std::mem::offset_of!(P, wb_next), end = const std::mem::offset_of!(P, wb_end),
    flush = sym flush, wide = sym WIDE,
);

pub unsafe fn reserve(size: usize) -> *mut u8 {
    let p = libc::mmap(null_mut(), size, libc::PROT_READ | libc::PROT_WRITE,
        libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE, -1, 0);
    if p == libc::MAP_FAILED {
        crate::fatal("runtime: cannot reserve address space");
    }
    // A core dump sent to a pipe contains the unused part as zeros, which never ends.
    libc::madvise(p, size, libc::MADV_DONTDUMP);
    p.cast()
}

pub fn random() -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut s = STATE.load(Relaxed);
    if s == 0 {
        let mut b = [0u8; 8];
        unsafe { libc::getrandom(b.as_mut_ptr().cast(), 8, 0) };
        s = u64::from_le_bytes(b) | 1;
    }
    s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    STATE.store(s, Relaxed);
    let z = (s ^ (s >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

// runtime.GC clears the stack below it. Frames have slots that are not initialised, so that
// pointers left by earlier calls would keep objects alive.
std::arch::global_asm!(
    ".globl rt_clear_below", ".type rt_clear_below,@function",
    "rt_clear_below:",
    "lea rdi, [rsp - 16384]", "mov ecx, 2048", "xor eax, eax", "rep stosq", "ret",
);

// Before calls that reach runtime.GC, see Emit::clear_dead. Preserves all registers.
std::arch::global_asm!(
    ".globl rt_clear_stack", ".type rt_clear_stack,@function",
    "rt_clear_stack:",
    "push rax", "push rcx", "push rdi",
    "lea rdi, [rsp - 4096]", "mov ecx, 512", "xor eax, eax", "rep stosq",
    "pop rdi", "pop rcx", "pop rax",
    "mov qword ptr [rsp - 8], 0", "mov qword ptr [rsp - 16], 0", "mov qword ptr [rsp - 24], 0", "ret",
);

// ---- static data

#[no_mangle]
pub extern "C" fn rt_roots() -> Pair {
    let p = crate::program();
    Pair(p.roots as usize, p.nroots)
}
extern "C" {
    static __executable_start: u8;
    static __bss_start: u8;
    static _end: u8;
}
#[repr(C)]
pub struct StaticData(usize, usize, usize);
/// The memory of the executable: its beginning, that of the zeroed part, and the end.
#[no_mangle]
pub extern "C" fn rt_static_data(out: &mut StaticData) {
    *out = StaticData(addr_of!(__executable_start) as usize, addr_of!(__bss_start) as usize, addr_of!(_end) as usize);
}
pub fn is_static(p: usize) -> bool {
    (addr_of!(__executable_start) as usize..addr_of!(_end) as usize).contains(&p)
}
/// Is `p` in a Go variable that can contain pointers?
#[no_mangle]
pub unsafe extern "C" fn rt_is_global(p: usize) -> bool {
    static SORTED: std::sync::OnceLock<Vec<(usize, usize)>> = std::sync::OnceLock::new();
    let v = SORTED.get_or_init(|| {
        let roots = unsafe { std::slice::from_raw_parts(crate::program().roots, crate::program().nroots) };
        let mut v: Vec<_> = roots.iter().map(|r| (r.ptr as usize, r.ptr as usize + r.size * r.n)).collect();
        v.sort();
        v
    });
    let i = v.partition_point(|r| r.0 <= p);
    i > 0 && p < v[i - 1].1
}
