//! Allocator and stop-the-world mark and sweep collector.
//!
//! The heap is one reserved range of 8 KiB pages. A span is a run of pages
//! holding objects of one size. Everything here runs under the runtime lock,
//! and nothing here may call malloc: a stopped thread may hold its locks.

use crate::sched::{self, G};
use std::mem::size_of;
use std::ptr::{addr_of_mut, null_mut};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const PAGE: usize = 8192;
const HEAP_SIZE: usize = 1 << 38;
const NPAGES: usize = HEAP_SIZE / PAGE;
const MAX_SMALL: usize = 32768;

/// Go's size classes (runtime/sizeclasses.go). `cap` after `append` depends on them.
pub const CLASSES: [u16; 67] = [
    8, 16, 24, 32, 48, 64, 80, 96, 112, 128, 144, 160, 176, 192, 208, 224, 240, 256, 288, 320, 352, 384, 416, 448,
    480, 512, 576, 640, 704, 768, 896, 1024, 1152, 1280, 1408, 1536, 1792, 2048, 2304, 2688, 3072, 3200, 3456, 4096,
    4864, 5376, 6144, 6528, 6784, 6912, 8192, 9472, 9728, 10240, 10880, 12288, 13568, 14336, 16384, 18432, 19072,
    20480, 21760, 24576, 27264, 28672, 32768,
];

#[repr(C)]
struct Span {
    start: usize,
    npages: usize,
    /// 0 for a free span.
    elem: usize,
    n: usize,
    free: usize,
    /// Allocation scans for a free slot from here.
    cursor: usize,
    noscan: bool,
    next_free: *mut Span,
    alloc: [u64; 16],
    mark: [u64; 16],
}

struct Heap {
    base: usize,
    used_pages: usize,
    /// Page number to span index + 1.
    page_span: *mut u32,
    spans: *mut Span,
    nspans: usize,
    /// Current span per class, scan and noscan.
    current: [[*mut Span; 2]; 68],
    /// Spans with free slots, per class, linked by `next_free`.
    partial: [[*mut Span; 2]; 68],
    free_spans: *mut Span,
    live: usize,
    next_gc: usize,
    stack: *mut usize,
    sp: usize,
    stress: bool,
}

static mut HEAP: Heap = Heap {
    base: 0, used_pages: 0, page_span: null_mut(), spans: null_mut(), nspans: 0, current: [[null_mut(); 2]; 68],
    partial: [[null_mut(); 2]; 68], free_spans: null_mut(), live: 0, next_gc: 4 << 20, stack: null_mut(), sp: 0, stress: false,
};
pub static COLLECTIONS: AtomicU64 = AtomicU64::new(0);

unsafe fn reserve(size: usize) -> *mut u8 {
    let p = libc::mmap(null_mut(), size, libc::PROT_READ | libc::PROT_WRITE,
        libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE, -1, 0);
    if p == libc::MAP_FAILED {
        crate::fatal("runtime: cannot reserve address space");
    }
    p.cast()
}

pub unsafe fn init() {
    let h = &mut *addr_of_mut!(HEAP);
    h.base = (reserve(HEAP_SIZE + PAGE) as usize).next_multiple_of(PAGE);
    h.page_span = reserve(NPAGES * 4).cast();
    h.spans = reserve(NPAGES * size_of::<Span>()).cast();
    h.stack = reserve(HEAP_SIZE / 8).cast();
    h.stress = std::env::var_os("DYIGO_GCSTRESS").is_some_and(|v| v != "0");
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

fn class_of(size: usize) -> usize {
    CLASSES.partition_point(|c| (*c as usize) < size)
}

/// The size gc would allocate for `size` bytes (runtime/msize.go).
pub fn round_up_size(size: usize) -> usize {
    if size <= MAX_SMALL { if size == 0 { 0 } else { CLASSES[class_of(size)] as usize } } else { size.next_multiple_of(PAGE) }
}

impl Heap {
    unsafe fn new_span(&mut self, npages: usize, elem: usize, noscan: bool) -> *mut Span {
        // First fit among free spans.
        let mut link: *mut *mut Span = &mut self.free_spans;
        while !(*link).is_null() && (**link).npages < npages {
            link = addr_of_mut!((**link).next_free);
        }
        let s = if !(*link).is_null() {
            let s = *link;
            if (*s).npages > npages + npages / 4 {
                // Split; the tail becomes a span of its own.
                let tail = self.span_slot((*s).start + npages * PAGE, (*s).npages - npages);
                (*tail).next_free = (*s).next_free;
                *link = tail;
                (*s).npages = npages;
            } else {
                *link = (*s).next_free;
            }
            libc::memset((*s).start as _, 0, (*s).npages * PAGE);
            s
        } else {
            if self.used_pages + npages > NPAGES {
                crate::fatal("runtime: out of memory");
            }
            let start = self.base + self.used_pages * PAGE;
            self.used_pages += npages;
            self.span_slot(start, npages)
        };
        let sp = &mut *s;
        sp.elem = elem;
        sp.n = if elem > MAX_SMALL { 1 } else { (sp.npages * PAGE / elem).min(1024) };
        sp.free = sp.n;
        sp.cursor = 0;
        sp.noscan = noscan;
        sp.next_free = null_mut();
        sp.alloc = [0; 16];
        sp.mark = [0; 16];
        s
    }

    /// Claims a descriptor and points the pages at it.
    unsafe fn span_slot(&mut self, start: usize, npages: usize) -> *mut Span {
        let s = self.spans.add(self.nspans);
        self.nspans += 1;
        (*s).start = start;
        (*s).npages = npages;
        (*s).elem = 0;
        let first = (start - self.base) / PAGE;
        for p in first..first + npages {
            *self.page_span.add(p) = self.nspans as u32;
        }
        s
    }

    unsafe fn alloc(&mut self, size: usize, noscan: bool) -> *mut u8 {
        if size > MAX_SMALL {
            let s = self.new_span(size.div_ceil(PAGE), size, noscan);
            (*s).alloc[0] = 1;
            (*s).free = 0;
            self.live += (*s).npages * PAGE;
            return (*s).start as *mut u8;
        }
        let (c, k) = (class_of(size), noscan as usize);
        let elem = CLASSES[c] as usize;
        loop {
            let s = self.current[c][k];
            if !s.is_null() && (*s).free > 0 {
                let s = &mut *s;
                let mut w = s.cursor / 64;
                while s.alloc[w] == u64::MAX {
                    w += 1;
                }
                let i = w * 64 + s.alloc[w].trailing_ones() as usize;
                s.alloc[w] |= 1 << (i % 64);
                s.cursor = i;
                s.free -= 1;
                self.live += elem;
                let p = (s.start + i * elem) as *mut u8;
                libc::memset(p.cast(), 0, elem);
                return p;
            }
            let next = self.partial[c][k];
            self.current[c][k] = if next.is_null() {
                let pages = if elem <= 1024 { 1 } else { (elem * 8).div_ceil(PAGE) };
                self.new_span(pages, elem, noscan)
            } else {
                self.partial[c][k] = (*next).next_free;
                next
            };
        }
    }

    unsafe fn mark_ptr(&mut self, p: usize) {
        if p.wrapping_sub(self.base) >= self.used_pages * PAGE {
            return;
        }
        let i = *self.page_span.add((p - self.base) / PAGE);
        if i == 0 {
            return;
        }
        let s = &mut *self.spans.add(i as usize - 1);
        if s.elem == 0 {
            return;
        }
        let o = if s.n == 1 { 0 } else { (p - s.start) / s.elem };
        if o >= s.n {
            return;
        }
        let (w, b) = (o / 64, 1u64 << (o % 64));
        if s.alloc[w] & b == 0 || s.mark[w] & b != 0 {
            return;
        }
        s.mark[w] |= b;
        if !s.noscan {
            *self.stack.add(self.sp) = s.start + o * s.elem;
            *self.stack.add(self.sp + 1) = s.elem;
            self.sp += 2;
        }
    }

    unsafe fn scan(&mut self, lo: usize, hi: usize) {
        let mut p = lo.next_multiple_of(8);
        while p + 8 <= hi {
            self.mark_ptr(*(p as *const usize));
            p += 8;
        }
        while self.sp > 0 {
            self.sp -= 2;
            let (start, size) = (*self.stack.add(self.sp), *self.stack.add(self.sp + 1));
            let mut p = start;
            while p + 8 <= start + size {
                self.mark_ptr(*(p as *const usize));
                p += 8;
            }
        }
    }

    unsafe fn collect(&mut self, own_sp: usize) {
        sched::stop_world();
        let prog = &*crate::PROGRAM;
        for i in 0..prog.nroots {
            let r = &*prog.roots.add(i);
            self.scan(r.ptr as usize, r.ptr as usize + r.size);
        }
        let me = sched::getg();
        let mut g = sched::first_g();
        while !g.is_null() {
            // The G itself holds pointers (start closure, panic chain).
            self.scan(g as usize, g as usize + size_of::<G>());
            let sp = if g == me { own_sp } else { (*g).sp };
            if sp != 0 {
                self.scan(sp - 128, (*g).stack_hi);
            }
            let uc = (*g).context;
            if !uc.is_null() {
                let r = &(*uc).uc_mcontext.gregs;
                self.scan(r.as_ptr() as usize, r.as_ptr() as usize + size_of_val(r));
                let fp = (*uc).uc_mcontext.fpregs;
                if !fp.is_null() {
                    let x = addr_of_mut!((*fp)._xmm) as usize;
                    self.scan(x, x + 256);
                }
            }
            g = (*g).next;
        }
        self.sweep();
        COLLECTIONS.fetch_add(1, Relaxed);
        sched::start_world();
    }

    unsafe fn sweep(&mut self) {
        self.partial = [[null_mut(); 2]; 68];
        self.current = [[null_mut(); 2]; 68];
        self.free_spans = null_mut();
        self.live = 0;
        let mut i = 0;
        let mut last_free: *mut Span = null_mut();
        while i < self.nspans {
            let sp = self.spans.add(i);
            let s = &mut *sp;
            i += 1;
            if s.npages == 0 {
                continue;
            }
            let used: usize = if s.elem == 0 { 0 } else { s.mark.iter().map(|w| w.count_ones() as usize).sum() };
            if used == 0 {
                s.elem = 0;
                // Merge with the preceding free span if adjacent.
                if !last_free.is_null() && (*last_free).start + (*last_free).npages * PAGE == s.start {
                    let first = (s.start - self.base) / PAGE;
                    let idx = last_free.offset_from(self.spans) as u32 + 1;
                    for p in first..first + s.npages {
                        *self.page_span.add(p) = idx;
                    }
                    (*last_free).npages += s.npages;
                    s.npages = 0;
                } else {
                    s.next_free = self.free_spans;
                    self.free_spans = sp;
                    last_free = sp;
                }
                continue;
            }
            s.alloc = s.mark;
            s.mark = [0; 16];
            s.free = s.n - used;
            s.cursor = 0;
            if s.n == 1 {
                self.live += s.npages * PAGE;
            } else {
                self.live += used * s.elem;
            }
            if s.free > 0 {
                let (c, k) = (class_of(s.elem), s.noscan as usize);
                s.next_free = self.partial[c][k];
                self.partial[c][k] = sp;
            }
        }
        self.next_gc = (self.live * 2).max(4 << 20);
    }
}

// Pushes the callee-saved registers so that the scan of our own stack sees them.
std::arch::global_asm!(
    ".globl rt_with_regs", ".type rt_with_regs,@function",
    "rt_with_regs:",
    "push rbp", "push rbx", "push r12", "push r13", "push r14", "push r15", "sub rsp, 8",
    "mov rax, rdi", "mov rdi, rsp", "call rax",
    "add rsp, 8", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp", "ret",
);
extern "C" {
    pub fn rt_with_regs(f: unsafe extern "C" fn(sp: usize));
}

unsafe extern "C" fn collect_here(sp: usize) {
    // `sp - 128` is scanned for other threads' red zones; ours is in use but readable.
    (*addr_of_mut!(HEAP)).collect(sp);
}

/// The address of all zero-size objects.
#[no_mangle]
pub static mut rt_zerobase: u64 = 0;

pub unsafe fn alloc_raw(size: usize, noscan: bool) -> *mut u8 {
    if size == 0 {
        return addr_of_mut!(rt_zerobase).cast();
    }
    if size > 1 << 47 {
        crate::fatal("runtime: out of memory");
    }
    sched::lock();
    let h = &mut *addr_of_mut!(HEAP);
    if h.live >= h.next_gc || h.stress {
        rt_with_regs(collect_here);
    }
    // One spare byte keeps a one-past-the-end pointer inside the object (risk R1).
    let p = h.alloc(size + 1, noscan);
    sched::unlock();
    p
}

#[no_mangle]
pub unsafe extern "C" fn rt_alloc(size: u64, noscan: bool) -> *mut u8 {
    alloc_raw(size as usize, noscan)
}
