//! Allocator and stop-the-world mark and sweep collector.
//!
//! The heap is one reserved range of 8 KiB pages. A span is a run of pages
//! holding objects of one size. Everything here runs under the runtime lock,
//! and nothing here may call malloc: a stopped thread may hold its locks.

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
    /// GOGC; negative if off.
    percent: i64,
    /// Objects allocated and freed, by size class; 0 for large ones.
    counts: [[u64; 2]; 68],
    total_alloc: u64,
    collections: usize,
    pause_total: u64,
    /// Duration and end of the last collections.
    pauses: [[u64; 2]; 256],
}

static mut HEAP: Heap = Heap {
    base: 0, used_pages: 0, page_span: null_mut(), spans: null_mut(), nspans: 0, current: [[null_mut(); 2]; 68],
    partial: [[null_mut(); 2]; 68], free_spans: null_mut(), live: 0, next_gc: 4 << 20, stack: null_mut(), sp: 0, stress: false,
    percent: 100, counts: [[0; 2]; 68], total_alloc: 0, collections: 0, pause_total: 0, pauses: [[0; 2]; 256],
};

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
            self.total_alloc += ((*s).npages * PAGE) as u64;
            self.counts[0][0] += 1;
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
                self.total_alloc += elem as u64;
                self.counts[c + 1][0] += 1;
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
        if s.elem == 0 {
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
            if s.elem != 0 {
                let before: u32 = s.alloc.iter().map(|w| w.count_ones()).sum();
                let c = if s.elem > MAX_SMALL { 0 } else { class_of(s.elem) + 1 };
                self.counts[c][1] += before as u64 - used as u64;
            }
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
        self.set_goal();
    }
    fn set_goal(&mut self) {
        let p = self.percent as usize;
        self.next_gc = if self.percent < 0 { usize::MAX } else { (self.live + self.live / 100 * p).max((4 << 20) / 100 * p) };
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

#[no_mangle]
pub unsafe extern "C" fn rt_gc() {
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
    pause_ns: [u64; 256],
    pause_end: [u64; 256],
    by_size: [[u64; 2]; 68],
}
#[no_mangle]
pub unsafe extern "C" fn rt_memstats(m: *mut MemStats) {
    sched::lock();
    let (h, m) = (&*addr_of!(HEAP), &mut *m);
    m.alloc = h.live as u64;
    m.total_alloc = h.total_alloc;
    m.sys = (h.used_pages * PAGE) as u64;
    m.inuse = (0..h.nspans).map(|i| &*h.spans.add(i)).filter(|s| s.elem != 0).map(|s| (s.npages * PAGE) as u64).sum();
    m.mallocs = h.counts.iter().map(|c| c[0]).sum();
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
    m.by_size = h.counts;
    sched::unlock();
}

// ---- finalizers, cleanups and weak pointers

// Kinds of specials, as in overlay/runtime/mfinal.go.
const FINALIZER: usize = 0;
const WEAK: usize = 2;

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
    let unique = kind == FINALIZER || kind == WEAK;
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
