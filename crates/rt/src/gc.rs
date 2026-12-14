//! Allocator and stop-the-world mark and sweep collector.
//!
//! The heap is one reserved range of 8 KiB pages. A span is a run of pages
//! holding objects of one size. Each processor owns a span per size class, from which the
//! goroutine that runs on it allocates without a lock (`Cache`). `LOCK` is for everything else.
//!
//! A collection runs on g0 of the goroutine that needs it, with the world stopped. Then everything
//! that refers to objects is in memory, see `Heap::mark_roots`.

use crate::asm::getg;
use crate::lock::{lock, unlock};
use crate::proc;
use crate::runtime2::*;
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

static LOCK: Mutex = Mutex::new();
static mut HEAP: Heap = Heap {
    base: 0, used_pages: 0, page_span: null_mut(), spans: null_mut(), nspans: 0, free_descriptors: null_mut(),
    partial: [[null_mut(); 2]; 68], free_spans: null_mut(), live: 0, next_gc: 4 << 20, limit: usize::MAX, stack: null_mut(), sp: 0, stress: false,
    percent: 100, counts: [[0; 2]; 68], large: 0, collections: 0, pause_total: 0, pauses: [[0; 2]; 256],
};

/// The spans a processor allocates small objects from. A collection takes them away.
#[repr(C)]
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
    /// Gives the spans back. With the world stopped, or the lock held by the owner.
    unsafe fn flush(&mut self) {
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

/// For a processor that is not used any more.
pub unsafe fn flush(c: &mut Cache) {
    lock(&LOCK);
    c.flush();
    unlock(&LOCK);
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

    fn due(&self) -> bool {
        self.live >= self.next_gc || self.stress
    }
    /// Marks what the program can reach directly. All goroutines are stopped in calls of functions
    /// that save the registers, or have done that before a system call. Other threads that are not
    /// stopped have no processor, and so no pointers to objects.
    unsafe fn mark_roots(&mut self, now: i64) {
        let prog = crate::program();
        for i in 0..prog.nroots {
            let r = &*prog.roots.add(i);
            self.scan(r.ptr as usize, r.ptr as usize + r.size);
        }
        // Timers, sudogs. They are in the Go part.
        for pp in proc::each_p() {
            self.scan(pp as usize, pp as usize + std::mem::offset_of!(P, schedtick));
        }
        let mut mp = proc::allm();
        while !mp.is_null() {
            self.scan(mp as usize, mp as usize + size_of::<M>());
            mp = (*mp).alllink;
        }
        proc::for_each_g(|gp| {
            let status = proc::readgstatus(gp) & !Gscan;
            if matches!(status, Gidle | Gdead | Gdeadextra) {
                return;
            }
            if status == Gwaiting && (*gp).waitsince == 0 {
                (*gp).waitsince = now;
            }
            self.scan(gp as usize, gp as usize + size_of::<G>());
            // In a system call, or on the way out of it without a processor.
            let sp = if (*gp).syscallsp != 0 { (*gp).syscallsp } else { (*gp).sched.sp };
            self.scan(sp, (*gp).stack.hi);
        });
    }
    unsafe fn collect(&mut self, start: i64) {
        // No goroutine is pinned, since those are not preempted.
        (crate::program().hooks.clear_pools)();
        self.mark_roots(start);
        self.mark_specials();
        self.sweep();
        let end = crate::os::rt_nanotime();
        let wall = crate::os::rt_walltime();
        self.pauses[self.collections % 256] = [(end - start) as u64, (wall.0 * 1_000_000_000 + wall.1) as u64];
        self.pause_total += (end - start) as u64;
        self.collections += 1;
        LAST_END = end;
        proc::free_stacks();
    }

    unsafe fn sweep(&mut self) {
        for pp in proc::each_p() {
            (*pp).mcache.flush();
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
        let p = self.percent.max(0) as usize;
        // At least sweepMinHeapDistance, as in the oracle's mgcpacer.go, and room for the spans that
        // processors need after each collection, whose free slots count as used. Otherwise a low
        // GOGC leaves time for nothing else.
        let spans = (unsafe { proc::rt_gomaxprocs() } as usize).min(64) * (64 << 10);
        let distance = (self.live / 100 * p).max(1 << 20).max(spans);
        let goal = if self.percent < 0 { usize::MAX } else { (self.live + distance).max((4 << 20) / 100 * p) };
        // Near the limit, collect more often, but not all the time.
        self.next_gc = goal.min(self.limit.max(self.live + self.live / 16 + (1 << 20)));
    }
}

/// Semaphores of runtime/sema.go. `GCSEMA` is held during a collection, `WORLDSEMA` by whoever stops
/// the world.
static mut GCSEMA: u32 = 1;
static mut WORLDSEMA: u32 = 1;

/// Runs `f` on g0 with the world stopped. For goroutines without locks.
pub unsafe fn stop_the_world(f: impl FnOnce()) {
    let hooks = &crate::program().hooks;
    let collecting = std::mem::replace(&mut (*getg()).collecting, true);
    (hooks.semacquire)(addr_of_mut!(GCSEMA));
    (hooks.semacquire)(addr_of_mut!(WORLDSEMA));
    proc::with_stopped_world(f);
    (hooks.semrelease)(addr_of_mut!(WORLDSEMA));
    (hooks.semrelease)(addr_of_mut!(GCSEMA));
    (*getg()).collecting = collecting;
}

/// Collects garbage if it is still `due` when others that had the same idea are done.
#[inline(never)]
unsafe fn gc_start(due: unsafe fn() -> bool) {
    let (gp, hooks) = (getg(), &crate::program().hooks);
    (*gp).collecting = true;
    (hooks.semacquire)(addr_of_mut!(GCSEMA));
    if due() {
        (hooks.semacquire)(addr_of_mut!(WORLDSEMA));
        proc::with_stopped_world(|| {
            let start = crate::os::rt_nanotime();
            (*addr_of_mut!(HEAP)).collect(start)
        });
        (hooks.semrelease)(addr_of_mut!(WORLDSEMA));
        // Finalizers found by it.
        lock(&LOCK);
        let fing = if FINALIZERS.is_null() { null_mut() } else { std::mem::replace(&mut *addr_of_mut!(FINALIZER_G), null_mut()) };
        unlock(&LOCK);
        if !fing.is_null() {
            proc::ready(fing, true);
        }
    }
    (hooks.semrelease)(addr_of_mut!(GCSEMA));
    (*gp).collecting = false;
}
unsafe fn heap_due() -> bool {
    (*addr_of!(HEAP)).due()
}
/// Before an allocation that needs memory. Not on g0 or while the caller holds locks: oracle: gcStart.
#[inline]
unsafe fn collect_if_due(gp: *mut G) {
    if heap_due() {
        let mp = (*gp).m;
        if gp == (*mp).curg && (*mp).locks == 0 && (*mp).mallocing == 0 && (*mp).preemptoff.len == 0 && !(*gp).collecting {
            gc_start(heap_due);
        }
    }
}

/// sysmon forces a collection if there has been none for this long.
pub const FORCE_PERIOD: i64 = 2 * 60 * 1_000_000_000;
static mut LAST_END: i64 = 0;
pub unsafe fn force_due(now: i64) -> bool {
    LAST_END != 0 && now - LAST_END > FORCE_PERIOD && (*addr_of!(HEAP)).percent >= 0
}
#[no_mangle]
pub unsafe extern "C" fn rt_gc_force() {
    gc_start(|| force_due(crate::os::rt_nanotime()));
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
    let gp = getg();
    // One spare byte keeps a one-past-the-end pointer inside the object (risk R1).
    let size = size + 1;
    if size > MAX_SMALL {
        collect_if_due(gp);
        lock(&LOCK);
        let s = &*h.alloc_large(size, noscan);
        let (p, zero, len) = (s.start as *mut u8, s.zero, s.npages * PAGE);
        unlock(&LOCK);
        // Not under the lock. Old contents can only keep other objects alive.
        if !zero {
            libc::memset(p.cast(), 0, len);
        }
        return p;
    }
    let (c, k) = (class_of(size), noscan as usize);
    if h.stress {
        collect_if_due(gp);
    }
    loop {
        // Again each time, since a collection may move the goroutine.
        let pp = (*(*gp).m).p;
        if pp.is_null() {
            crate::fatal("mallocgc called without a P or outside bootstrapping");
        }
        let p = (*pp).mcache.alloc(c, k);
        if !p.is_null() {
            return p;
        }
        if !h.stress {
            collect_if_due(gp);
        }
        let cache = &mut (*(*(*gp).m).p).mcache;
        lock(&LOCK);
        h.refill(cache, c, k);
        unlock(&LOCK);
    }
}

#[no_mangle]
pub unsafe extern "C" fn rt_alloc(size: u64, noscan: bool) -> *mut u8 {
    alloc_raw(size as usize, noscan)
}

unsafe extern "C" fn gc() {
    // Programs expect runtime.GC to find what goroutines no longer use, even those that have only
    // just been woken, since the oracle knows which variables are live. Here stacks are scanned
    // conservatively, and a goroutine that was made ready keeps the frames it blocked in until it
    // runs. So let them.
    // But not for long if there is always work.
    let start = crate::os::rt_nanotime();
    while proc::any_runnable() && crate::os::rt_nanotime() - start < 100_000 {
        proc::rt_gosched();
    }
    gc_start(|| true);
}
#[no_mangle]
pub unsafe extern "C" fn rt_gc_percent(percent: i32) -> i32 {
    lock(&LOCK);
    let h = &mut *addr_of_mut!(HEAP);
    let old = h.percent as i32;
    h.percent = percent as i64;
    h.set_goal();
    unlock(&LOCK);
    old
}

#[no_mangle]
pub unsafe extern "C" fn rt_gc_limit(limit: usize) {
    lock(&LOCK);
    let h = &mut *addr_of_mut!(HEAP);
    h.limit = limit;
    h.set_goal();
    unlock(&LOCK);
}
/// Returns all free memory to the system.
#[no_mangle]
pub unsafe extern "C" fn rt_gc_release() {
    lock(&LOCK);
    (*addr_of_mut!(HEAP)).release(0);
    unlock(&LOCK);
}

/// Start and size of the heap object that contains `p`, or zeros.
#[no_mangle]
pub unsafe extern "C" fn rt_object(p: usize) -> Pair {
    lock(&LOCK);
    let h = &*addr_of!(HEAP);
    let r = h.find(p).map_or(Pair(0, 0), |(s, o)| Pair((*s).start + o * (*s).elem, (*s).elem));
    unlock(&LOCK);
    r
}
/// Is `p` in an object without pointers?
#[no_mangle]
pub unsafe extern "C" fn rt_object_noscan(p: usize) -> bool {
    lock(&LOCK);
    let r = (*addr_of!(HEAP)).find(p).is_some_and(|(s, _)| (*s).noscan);
    unlock(&LOCK);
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
    stop_the_world(|| memstats(&*addr_of!(HEAP), &mut *m));
}
unsafe fn memstats(h: &Heap, m: &mut MemStats) {
    m.by_size = h.counts;
    m.alloc = h.live as u64;
    for pp in proc::each_p() {
        let cache = &(*pp).mcache;
        for s in cache.spans.iter().flatten().filter(|s| !s.is_null()) {
            m.alloc -= ((**s).free * (**s).elem) as u64;
        }
        for (all, n) in m.by_size.iter_mut().zip(&cache.counts) {
            all[0] += n;
        }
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
    m.stacks = proc::allglen() as u64 * 8192;
    m.num_gc = h.collections as u64;
    m.percent = h.percent;
    for i in 0..256 {
        [m.pause_ns[i], m.pause_end[i]] = h.pauses[i];
    }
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
    lock(&LOCK);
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
    unlock(&LOCK);
    ok
}
/// The payload of the entry, or null.
#[no_mangle]
pub unsafe extern "C" fn rt_special_get(p: usize, kind: usize) -> *mut u8 {
    lock(&LOCK);
    let i = *find_special(p, kind, null_mut());
    let r = if i == 0 { null_mut() } else { (*SPECIALS.add(i as usize - 1)).payload };
    unlock(&LOCK);
    r
}
/// Removes the entry with this payload, or any if it is null.
#[no_mangle]
pub unsafe extern "C" fn rt_special_remove(p: usize, kind: usize, payload: *mut u8) -> bool {
    lock(&LOCK);
    let link = find_special(p, kind, payload);
    let found = *link != 0;
    if found {
        free_special(link);
    }
    unlock(&LOCK);
    found
}

/// Waits for finalizers and returns the list of them.
#[no_mangle]
pub unsafe extern "C" fn rt_finalizer_next() -> *mut u8 {
    loop {
        lock(&LOCK);
        let f = FINALIZERS;
        FINALIZERS = null_mut();
        FINALIZERS_BUSY = !f.is_null();
        if !f.is_null() {
            unlock(&LOCK);
            return f.cast();
        }
        FINALIZER_G = getg();
        proc::goparkunlock(&LOCK, WAIT_FINALIZER);
    }
}
/// Have all finalizers found so far been run?
#[no_mangle]
pub unsafe extern "C" fn rt_finalizers_idle() -> bool {
    lock(&LOCK);
    let r = FINALIZERS.is_null() && !FINALIZERS_BUSY;
    unlock(&LOCK);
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
