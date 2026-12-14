//! Allocator and stop-the-world mark and sweep collector.
//!
//! The heap is one reserved range of 8 KiB pages. A span is a run of pages
//! holding objects of one size. Everything here runs under the runtime lock,
//! except for small allocations: each goroutine owns a span per size class, from which it
//! allocates without the lock (`Cache`). Nothing here may call malloc: a stopped thread
//! may hold its locks.

use crate::sched::{self, G};
use crate::types::Pair;
use std::mem::size_of;
use std::ptr::{addr_of, addr_of_mut, null_mut};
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
    /// The pages of a free span are zero: never used, or returned to the system.
    zero: bool,
    /// In a list of free or partially used spans, or of free descriptors.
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
    free_descriptors: *mut Span,
    /// Spans with free slots that nobody owns, per class, linked by `next_free`.
    partial: [[*mut Span; 2]; 68],
    /// In the order of addresses, except for those used since the last collection.
    free_spans: *mut Span,
    /// Bytes in objects, including the free slots of spans owned by goroutines.
    live: usize,
    next_gc: usize,
    /// GOMEMLIMIT.
    limit: usize,
    stack: *mut usize,
    sp: usize,
    stress: bool,
    /// GOGC; negative if off.
    percent: i64,
    /// Objects allocated and freed, by size class; 0 for large ones. Without the counts in
    /// caches.
    counts: [[u64; 2]; 68],
    /// Bytes of large objects allocated.
    large: u64,
    collections: usize,
    pause_total: u64,
    /// Duration and end of the last collections.
    pauses: [[u64; 2]; 256],
}

static mut HEAP: Heap = Heap {
    base: 0, used_pages: 0, page_span: null_mut(), spans: null_mut(), nspans: 0, free_descriptors: null_mut(),
    partial: [[null_mut(); 2]; 68], free_spans: null_mut(), live: 0, next_gc: 4 << 20, limit: usize::MAX, stack: null_mut(), sp: 0, stress: false,
    percent: 100, counts: [[0; 2]; 68], large: 0, collections: 0, pause_total: 0, pauses: [[0; 2]; 256],
};

/// The spans a goroutine allocates small objects from. Only its thread touches them, within
/// `sched::uninterrupted`; a collection takes them away.
pub struct Cache {
    spans: [[*mut Span; 2]; 68],
    /// Objects allocated, by size class.
    counts: [u64; 68],
}
impl Cache {
    pub const fn new() -> Cache {
        Cache { spans: [[null_mut(); 2]; 68], counts: [0; 68] }
    }
    unsafe fn alloc(&mut self, c: usize, k: usize) -> *mut u8 {
        let s = self.spans[c][k];
        if s.is_null() || (*s).free == 0 {
            return null_mut();
        }
        let s = &mut *s;
        let mut w = s.cursor / 64;
        while s.alloc[w] == u64::MAX {
            w += 1;
        }
        let i = w * 64 + s.alloc[w].trailing_ones() as usize;
        s.alloc[w] |= 1 << (i % 64);
        s.cursor = i;
        s.free -= 1;
        self.counts[c + 1] += 1;
        let p = (s.start + i * s.elem) as *mut u8;
        libc::memset(p.cast(), 0, s.elem);
        p
    }
    /// Gives the spans back. With the lock held, by the thread itself or with the world stopped.
    pub unsafe fn flush(&mut self) {
        let h = &mut *addr_of_mut!(HEAP);
        for c in 0..CLASSES.len() {
            for k in 0..2 {
                let s = std::mem::replace(&mut self.spans[c][k], null_mut());
                if !s.is_null() && (*s).free > 0 {
                    h.live -= (*s).free * (*s).elem;
                    (*s).next_free = h.partial[c][k];
                    h.partial[c][k] = s;
                }
            }
        }
        for (n, all) in self.counts.iter_mut().zip(&mut h.counts) {
            all[0] += std::mem::take(n);
        }
    }
}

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

/// The usable size that gc would allocate for `size` bytes (runtime/msize.go).
pub fn round_up_size(size: usize, noscan: bool) -> usize {
    const HEADER: usize = 8; // of objects with pointers that are larger than 512 bytes
    let header = if !noscan && size > 512 { HEADER } else { 0 };
    if size == 0 {
        0
    } else if size <= MAX_SMALL - HEADER {
        CLASSES[class_of(size + header)] as usize - header
    } else {
        size.next_multiple_of(PAGE)
    }
}

impl Heap {
    /// The pages are zero if `zero` is set.
    unsafe fn new_span(&mut self, npages: usize, elem: usize, noscan: bool) -> *mut Span {
        // First fit among free spans.
        let mut link: *mut *mut Span = &mut self.free_spans;
        while !(*link).is_null() && (**link).npages < npages {
            link = addr_of_mut!((**link).next_free);
        }
        let f = *link;
        let s = if f.is_null() {
            if self.used_pages + npages > NPAGES {
                crate::fatal("runtime: out of memory");
            }
            let start = self.base + self.used_pages * PAGE;
            self.used_pages += npages;
            self.descriptor(start, npages, true)
        } else if (*f).npages == npages {
            *link = (*f).next_free;
            f
        } else {
            // The front is taken, so that only two entries of the page table change.
            let start = (*f).start;
            (*f).start += npages * PAGE;
            (*f).npages -= npages;
            self.enter_page((*f).start, f);
            self.descriptor(start, npages, (*f).zero)
        };
        let sp = &mut *s;
        for i in 0..npages {
            self.enter_page(sp.start + i * PAGE, s);
        }
        sp.elem = elem;
        sp.n = if elem > MAX_SMALL { 1 } else { (npages * PAGE / elem).min(1024) };
        sp.free = sp.n;
        sp.cursor = 0;
        sp.noscan = noscan;
        sp.next_free = null_mut();
        sp.alloc = [0; 16];
        sp.mark = [0; 16];
        s
    }

    unsafe fn descriptor(&mut self, start: usize, npages: usize, zero: bool) -> *mut Span {
        let mut s = self.free_descriptors;
        if s.is_null() {
            s = self.spans.add(self.nspans);
            self.nspans += 1;
        } else {
            self.free_descriptors = (*s).next_free;
        }
        (*s).start = start;
        (*s).npages = npages;
        (*s).zero = zero;
        (*s).elem = 0;
        s
    }
    /// Every page in use has an entry, and the first page of every free span. Entries of other
    /// pages can be out of date.
    unsafe fn enter_page(&mut self, page: usize, s: *mut Span) {
        *self.page_span.add((page - self.base) / PAGE) = s.offset_from(self.spans) as u32 + 1;
    }

    unsafe fn alloc_large(&mut self, size: usize, noscan: bool) -> *mut Span {
        let s = self.new_span(size.div_ceil(PAGE), size, noscan);
        (*s).alloc[0] = 1;
        (*s).free = 0;
        self.live += (*s).npages * PAGE;
        self.large += ((*s).npages * PAGE) as u64;
        self.counts[0][0] += 1;
        s
    }

    /// Gives a cache a span with free slots.
    unsafe fn refill(&mut self, cache: &mut Cache, c: usize, k: usize) {
        let elem = CLASSES[c] as usize;
        let mut s = self.partial[c][k];
        if s.is_null() {
            let pages = if elem <= 1024 { 1 } else { (elem * 8).div_ceil(PAGE) };
            s = self.new_span(pages, elem, k == 1);
        } else {
            self.partial[c][k] = (*s).next_free;
        }
        self.live += (*s).free * elem;
        cache.spans[c][k] = s;
    }

    /// Returns free memory to the system until at most `keep` bytes of it are left.
    unsafe fn release(&mut self, keep: usize) {
        let (mut kept, mut s) = (0, self.free_spans);
        while !s.is_null() {
            let size = (*s).npages * PAGE;
            if !(*s).zero {
                if kept + size > keep {
                    libc::madvise((*s).start as _, size, libc::MADV_DONTNEED);
                    (*s).zero = true;
                } else {
                    kept += size;
                }
            }
            s = (*s).next_free;
        }
    }

    /// The span and index of the allocated object that contains `p`.
    unsafe fn find(&self, p: usize) -> Option<(*mut Span, usize)> {
        if p.wrapping_sub(self.base) >= self.used_pages * PAGE {
            return None;
        }
        let i = *self.page_span.add((p - self.base) / PAGE);
        if i == 0 {
            return None;
        }
        let sp = self.spans.add(i as usize - 1);
        let s = &*sp;
        if s.elem == 0 || p.wrapping_sub(s.start) >= s.npages * PAGE {
            return None;
        }
        let o = if s.n == 1 { 0 } else { (p - s.start) / s.elem };
        (o < s.n && s.alloc[o / 64] & 1 << (o % 64) != 0).then_some((sp, o))
    }
    /// Will the object survive? Memory outside of the heap does.
    unsafe fn marked(&self, p: usize) -> bool {
        self.find(p).is_none_or(|(s, o)| (*s).mark[o / 64] & 1 << (o % 64) != 0)
    }

    unsafe fn mark_ptr(&mut self, p: usize) {
        let Some((s, o)) = self.find(p) else { return };
        let s = &mut *s;
        let (w, b) = (o / 64, 1u64 << (o % 64));
        if s.mark[w] & b != 0 {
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
        self.drain();
    }
    /// Scans marked objects until there are none left.
    unsafe fn drain(&mut self) {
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

    unsafe fn collect_if_due(&mut self) {
        if self.live >= self.next_gc || self.stress {
            rt_with_regs(collect_here);
        }
    }
    unsafe fn collect(&mut self, own_sp: usize) {
        let start = crate::os::rt_nanotime();
        sched::stop_world();
        if !sched::any_pinned() {
            (crate::program().hooks.clear_pools)();
        }
        let prog = crate::program();
        for i in 0..prog.nroots {
            let r = &*prog.roots.add(i);
            self.scan(r.ptr as usize, r.ptr as usize + r.size);
        }
        let (lo, n) = crate::timer::roots();
        self.scan(lo, lo + n);
        crate::bubble::roots(|lo, hi| self.scan(lo, hi));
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
        self.mark_specials();
        self.sweep();
        let end = crate::os::rt_nanotime();
        let wall = crate::os::rt_walltime();
        self.pauses[self.collections % 256] = [(end - start) as u64, (wall.0 * 1_000_000_000 + wall.1) as u64];
        self.pause_total += (end - start) as u64;
        self.collections += 1;
        sched::start_world();
        // Finalizers found above.
        if !FINALIZERS.is_null() && !FINALIZER_G.is_null() {
            sched::ready(FINALIZER_G);
            FINALIZER_G = null_mut();
        }
    }

    unsafe fn sweep(&mut self) {
        let mut g = sched::first_g();
        while !g.is_null() {
            (*g).cache.flush();
            g = (*g).next;
        }
        self.partial = [[null_mut(); 2]; 68];
        self.free_spans = null_mut();
        self.live = 0;
        let (mut page, mut last_free): (usize, *mut Span) = (0, null_mut());
        let mut tail: *mut *mut Span = &mut self.free_spans;
        while page < self.used_pages {
            let sp = self.spans.add(*self.page_span.add(page) as usize - 1);
            let s = &mut *sp;
            page += s.npages;
            let used: usize = if s.elem == 0 { 0 } else { s.mark.iter().map(|w| w.count_ones() as usize).sum() };
            if s.elem != 0 {
                let before: u32 = s.alloc.iter().map(|w| w.count_ones()).sum();
                let c = if s.elem > MAX_SMALL { 0 } else { class_of(s.elem) + 1 };
                self.counts[c][1] += before as u64 - used as u64;
            }
            if used == 0 {
                if s.elem != 0 {
                    s.elem = 0;
                    s.zero = false;
                }
                // Merge with the preceding free span if adjacent.
                if !last_free.is_null() && (*last_free).start + (*last_free).npages * PAGE == s.start {
                    (*last_free).npages += s.npages;
                    (*last_free).zero &= s.zero;
                    s.npages = 0;
                    s.next_free = self.free_descriptors;
                    self.free_descriptors = sp;
                } else {
                    s.next_free = null_mut();
                    *tail = sp;
                    tail = addr_of_mut!(s.next_free);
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
        self.set_goal();
        // Keep what will be allocated before the next collection, and some more.
        self.release((self.next_gc.saturating_sub(self.live) / 8).saturating_mul(9).min(self.limit.saturating_sub(self.live)).max(4 << 20));
    }
    fn set_goal(&mut self) {
        let p = self.percent as usize;
        let goal = if self.percent < 0 { usize::MAX } else { (self.live + self.live / 100 * p).max((4 << 20) / 100 * p) };
        // Goroutines need new spans after each collection, and their free slots count as used:
        // with a small goal there would be time for nothing else.
        let goal = goal.saturating_add(unsafe { sched::count() }.min(64) * (64 << 10));
        // Near the limit, collect more often, but not all the time.
        self.next_gc = goal.min(self.limit.max(self.live + self.live / 16 + (1 << 20)));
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

// rt_gc first clears the stack below it. Frames have slots that are not initialised, so that
// pointers left by earlier calls would keep objects alive.
std::arch::global_asm!(
    ".globl rt_gc", ".type rt_gc,@function",
    "rt_gc:",
    "push rbp", "mov rbp, rsp",
    "lea rdi, [rsp - 16384]", "mov ecx, 2048", "xor eax, eax", "rep stosq",
    "call {gc}", "pop rbp", "ret",
    gc = sym gc,
);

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
    let h = &mut *addr_of_mut!(HEAP);
    // One spare byte keeps a one-past-the-end pointer inside the object (risk R1).
    let size = size + 1;
    if size > MAX_SMALL {
        sched::lock();
        h.collect_if_due();
        let s = &*h.alloc_large(size, noscan);
        let (p, zero, len) = (s.start as *mut u8, s.zero, s.npages * PAGE);
        sched::unlock();
        // Not under the lock. Old contents can only keep other objects alive.
        if !zero {
            libc::memset(p.cast(), 0, len);
        }
        return p;
    }
    let (c, k, g) = (class_of(size), noscan as usize, sched::getg());
    if h.stress {
        sched::lock();
        h.collect_if_due();
        sched::unlock();
    }
    loop {
        let p = sched::uninterrupted(g, || (*g).cache.alloc(c, k));
        if !p.is_null() {
            return p;
        }
        sched::lock();
        h.collect_if_due();
        h.refill(&mut (*g).cache, c, k);
        sched::unlock();
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_alloc(size: u64, noscan: bool) -> *mut u8 {
    alloc_raw(size as usize, noscan)
}

unsafe extern "C" fn gc() {
    // The oracle parks the caller, which lets goroutines that are about to block
    // or end do so. Here it matters even more: a running thread keeps everything
    // alive that is left on its stack.
    let limit = crate::os::rt_nanotime() + 1_000_000;
    while sched::others_running() && crate::os::rt_nanotime() < limit {
        libc::sched_yield();
    }
    sched::lock();
    rt_with_regs(collect_here);
    sched::unlock();
}
#[no_mangle]
pub unsafe extern "C" fn rt_gc_percent(percent: i32) -> i32 {
    sched::lock();
    let h = &mut *addr_of_mut!(HEAP);
    let old = h.percent as i32;
    h.percent = percent as i64;
    h.set_goal();
    sched::unlock();
    old
}

#[no_mangle]
pub unsafe extern "C" fn rt_gc_limit(limit: usize) {
    sched::lock();
    let h = &mut *addr_of_mut!(HEAP);
    h.limit = limit;
    h.set_goal();
    sched::unlock();
}
/// Returns all free memory to the system.
#[no_mangle]
pub unsafe extern "C" fn rt_gc_release() {
    sched::lock();
    (*addr_of_mut!(HEAP)).release(0);
    sched::unlock();
}

/// Start and size of the heap object that contains `p`, or zeros.
#[no_mangle]
pub unsafe extern "C" fn rt_object(p: usize) -> Pair {
    sched::lock();
    let h = &*addr_of!(HEAP);
    let r = h.find(p).map_or(Pair(0, 0), |(s, o)| Pair((*s).start + o * (*s).elem, (*s).elem));
    sched::unlock();
    r
}
/// Is `p` in an object without pointers?
#[no_mangle]
pub unsafe extern "C" fn rt_object_noscan(p: usize) -> bool {
    sched::lock();
    let r = (*addr_of!(HEAP)).find(p).is_some_and(|(s, _)| (*s).noscan);
    sched::unlock();
    r
}
/// Is `p` in a Go variable that can contain pointers?
#[no_mangle]
pub unsafe extern "C" fn rt_is_global(p: usize) -> bool {
    static SORTED: std::sync::OnceLock<Vec<(usize, usize)>> = std::sync::OnceLock::new();
    let v = SORTED.get_or_init(|| {
        let roots = unsafe { std::slice::from_raw_parts(crate::program().roots, crate::program().nroots) };
        let mut v: Vec<_> = roots.iter().map(|r| (r.ptr as usize, r.ptr as usize + r.size)).collect();
        v.sort();
        v
    });
    let i = v.partition_point(|r| r.0 <= p);
    i > 0 && p < v[i - 1].1
}
/// Is `p` in the data of the executable, or the address of zero-size objects?
#[no_mangle]
pub unsafe extern "C" fn rt_is_static(p: usize) -> bool {
    extern "C" {
        static __executable_start: u8;
        static _end: u8;
    }
    (addr_of!(__executable_start) as usize..addr_of!(_end) as usize).contains(&p)
}

/// struct rtMemStats in overlay/runtime/mstats.go.
#[repr(C)]
pub struct MemStats {
    alloc: u64,
    total_alloc: u64,
    sys: u64,
    inuse: u64,
    objects: u64,
    mallocs: u64,
    next_gc: u64,
    last_gc: u64,
    pause_total: u64,
    stacks: u64,
    num_gc: u64,
    percent: i64,
    released: u64,
    pause_ns: [u64; 256],
    pause_end: [u64; 256],
    by_size: [[u64; 2]; 68],
}
#[no_mangle]
pub unsafe extern "C" fn rt_memstats(m: *mut MemStats) {
    sched::lock();
    let (h, m) = (&*addr_of!(HEAP), &mut *m);
    m.by_size = h.counts;
    m.alloc = h.live as u64;
    let mut g = sched::first_g();
    while !g.is_null() {
        // Running goroutines change these numbers meanwhile.
        let cache = &*addr_of!((*g).cache);
        for s in cache.spans.iter().flatten().filter(|s| !s.is_null()) {
            m.alloc -= ((**s).free * (**s).elem) as u64;
        }
        for (all, n) in m.by_size.iter_mut().zip(&cache.counts) {
            all[0] += n;
        }
        g = (*g).next;
    }
    m.total_alloc = h.large + m.by_size[1..].iter().zip(CLASSES).map(|(n, size)| n[0] * size as u64).sum::<u64>();
    m.sys = (h.used_pages * PAGE) as u64;
    let spans = || (0..h.nspans).map(|i| &*h.spans.add(i));
    m.inuse = spans().filter(|s| s.elem != 0).map(|s| (s.npages * PAGE) as u64).sum();
    m.released = spans().filter(|s| s.elem == 0 && s.zero).map(|s| (s.npages * PAGE) as u64).sum();
    m.mallocs = m.by_size.iter().map(|c| c[0]).sum();
    m.objects = m.mallocs - h.counts.iter().map(|c| c[1]).sum::<u64>();
    m.next_gc = h.next_gc as u64;
    m.last_gc = if h.collections == 0 { 0 } else { h.pauses[(h.collections - 1) % 256][1] };
    m.pause_total = h.pause_total;
    m.stacks = sched::rt_threads() as u64 * 16384;
    m.num_gc = h.collections as u64;
    m.percent = h.percent;
    for i in 0..256 {
        [m.pause_ns[i], m.pause_end[i]] = h.pauses[i];
    }
    sched::unlock();
}

// ---- finalizers, cleanups and weak pointers

// Kinds of specials, as in overlay/runtime/mfinal.go.
const FINALIZER: usize = 0;
const WEAK: usize = 2;
/// Remembers the bubble of an object, see synctest_associate.
const BUBBLE: usize = 3;

/// Something to do when an object becomes unreachable.
struct Special {
    /// The address it was registered for, anywhere in the object; 0 if free.
    ptr: usize,
    kind: usize,
    /// A heap object kept alive by this entry: `Finalizer`, or for weak pointers
    /// the word holding the address.
    payload: *mut u8,
    /// Next entry with the same hash, or next free entry; index + 1.
    next: u32,
}
/// First part of struct finalizer in overlay/runtime/mfinal.go.
#[repr(C)]
struct Finalizer {
    next: *mut Finalizer,
    arg: *mut u8,
}

const BUCKETS: usize = 1 << 16;
/// Entries and hash table, in memory outside of the malloc heap.
static mut SPECIALS: *mut Special = null_mut();
static mut NSPECIALS: usize = 0;
static mut FREE_SPECIAL: u32 = 0;
static mut TABLE: *mut u32 = null_mut();
/// Finalizers and cleanups to run; a root.
static mut FINALIZERS: *mut Finalizer = null_mut();
/// The goroutine that runs them, if it is waiting.
static mut FINALIZER_G: *mut G = null_mut();
static mut FINALIZERS_BUSY: bool = false;

unsafe fn bucket(p: usize) -> *mut u32 {
    if TABLE.is_null() {
        TABLE = reserve(BUCKETS * 4).cast();
        SPECIALS = reserve(size_of::<Special>() << 30).cast();
    }
    TABLE.add((p >> 3).wrapping_mul(0x9E37_79B9) % BUCKETS)
}
/// The link to the first matching entry, or to the end of the chain.
unsafe fn find_special(p: usize, kind: usize, payload: *mut u8) -> *mut u32 {
    let mut link = bucket(p);
    while *link != 0 {
        let s = &mut *SPECIALS.add(*link as usize - 1);
        if s.ptr == p && s.kind == kind && (payload.is_null() || s.payload == payload) {
            break;
        }
        link = &mut s.next;
    }
    link
}
unsafe fn free_special(link: *mut u32) {
    let i = *link;
    let s = &mut *SPECIALS.add(i as usize - 1);
    *link = s.next;
    *s = Special { ptr: 0, kind: 0, payload: null_mut(), next: FREE_SPECIAL };
    FREE_SPECIAL = i;
}

/// Fails if there is one already, except for cleanups.
#[no_mangle]
pub unsafe extern "C" fn rt_special_add(p: usize, kind: usize, payload: *mut u8) -> bool {
    sched::lock();
    let unique = matches!(kind, FINALIZER | WEAK | BUBBLE);
    let ok = !unique || *find_special(p, kind, null_mut()) == 0;
    if ok {
        let i = if FREE_SPECIAL != 0 {
            FREE_SPECIAL
        } else {
            let _ = bucket(p);
            NSPECIALS += 1;
            NSPECIALS as u32
        };
        let (s, b) = (SPECIALS.add(i as usize - 1), bucket(p));
        if i == FREE_SPECIAL {
            FREE_SPECIAL = (*s).next;
        }
        *s = Special { ptr: p, kind, payload, next: *b };
        *b = i;
    }
    sched::unlock();
    ok
}
/// The payload of the entry, or null.
#[no_mangle]
pub unsafe extern "C" fn rt_special_get(p: usize, kind: usize) -> *mut u8 {
    sched::lock();
    let i = *find_special(p, kind, null_mut());
    let r = if i == 0 { null_mut() } else { (*SPECIALS.add(i as usize - 1)).payload };
    sched::unlock();
    r
}
/// Removes the entry with this payload, or any if it is null.
#[no_mangle]
pub unsafe extern "C" fn rt_special_remove(p: usize, kind: usize, payload: *mut u8) -> bool {
    sched::lock();
    let link = find_special(p, kind, payload);
    let found = *link != 0;
    if found {
        free_special(link);
    }
    sched::unlock();
    found
}

/// Waits for finalizers and returns the list of them.
#[no_mangle]
pub unsafe extern "C" fn rt_finalizer_next() -> *mut u8 {
    loop {
        sched::lock();
        let f = FINALIZERS;
        FINALIZERS = null_mut();
        FINALIZERS_BUSY = !f.is_null();
        if !f.is_null() {
            sched::unlock();
            return f.cast();
        }
        FINALIZER_G = sched::getg();
        sched::park("finalizer wait");
    }
}
/// Have all finalizers found so far been run?
#[no_mangle]
pub unsafe extern "C" fn rt_finalizers_idle() -> bool {
    sched::lock();
    let r = FINALIZERS.is_null() && !FINALIZERS_BUSY;
    sched::unlock();
    r
}

impl Heap {
    /// The end of marking: decides what happens to unreachable objects with
    /// specials. Oracle: markrootSpans in mgcmark.go, sweep in mgcsweep.go.
    unsafe fn mark_specials(&mut self) {
        let list = std::slice::from_raw_parts_mut(if NSPECIALS == 0 { std::ptr::dangling_mut() } else { SPECIALS }, NSPECIALS);
        self.mark_ptr(FINALIZERS as usize);
        self.drain();
        for s in list.iter().filter(|s| s.ptr != 0) {
            self.mark_ptr(s.payload as usize);
            if s.kind == FINALIZER {
                // What the finalizer can reach stays, but not the object itself:
                // so finalizers run in the order of references.
                if let Some((sp, o)) = self.find(s.ptr) {
                    if !(*sp).noscan {
                        let p = (*sp).start + o * (*sp).elem;
                        self.scan(p, p + (*sp).elem);
                    }
                }
            }
            self.drain();
        }
        // Weak pointers are cleared before finalizers make objects reachable again.
        for s in list.iter_mut().filter(|s| s.ptr != 0 && s.kind == WEAK) {
            if !self.marked(s.ptr) {
                *s.payload.cast::<usize>() = 0;
                free_special(find_special(s.ptr, WEAK, s.payload));
            }
        }
        for s in list.iter().filter(|s| s.ptr != 0 && s.kind == BUBBLE) {
            if !self.marked(s.ptr) {
                free_special(find_special(s.ptr, BUBBLE, s.payload));
            }
        }
        for kind in [FINALIZER, FINALIZER + 1] {
            let mut i = 0;
            while i < NSPECIALS {
                let s = &*SPECIALS.add(i);
                i += 1;
                if s.ptr == 0 || s.kind != kind || self.marked(s.ptr) {
                    continue;
                }
                let f: *mut Finalizer = s.payload.cast();
                (*f).next = FINALIZERS;
                FINALIZERS = f;
                if kind == FINALIZER {
                    (*f).arg = s.ptr as *mut u8;
                }
                free_special(find_special(s.ptr, kind, s.payload));
            }
            if kind == FINALIZER {
                // Only now, as several objects can be equally unreachable.
                let mut f = FINALIZERS;
                while !f.is_null() {
                    self.mark_ptr((*f).arg as usize);
                    self.drain();
                    f = (*f).next;
                }
            }
        }
    }
}
