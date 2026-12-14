//! The allocator of the compiler: free lists by size in each thread. A compiler makes very many
//! small objects and strings, for which malloc takes a sixth of the time.
//!
//! Objects are in chunks, aligned to their size, of one region of addresses. `release` returns the
//! chunks in which nothing is left to the system, since the memory of the front end is not needed
//! while LLVM works.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ffi::{c_int, c_long, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering::*};

const CHUNK: usize = 1 << 20;
/// Larger objects come from the system.
const MAX: usize = 4 << 10;
/// Classes are 16 bytes apart up to 256 bytes, then four for each power of two.
const CLASSES: usize = 16 + 4 * 4;
/// Addresses for chunks, which are not used again after `release`.
const REGION: usize = 256 << 30;

extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: c_long) -> *mut c_void;
    fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
}

pub struct Pool;

/// At the start of each chunk.
#[repr(C, align(16))]
struct Chunk {
    /// Bytes given out so far, whether freed since or not; 0 while the chunk is filled.
    filled: usize,
    /// Bytes in free lists, during `release`.
    free: usize,
}

struct Lists {
    free: [*mut u8; CLASSES],
    /// The rest of the current chunk.
    at: *mut u8,
    end: *mut u8,
}

thread_local! {
    static LISTS: UnsafeCell<Lists> = const { UnsafeCell::new(Lists { free: [null_mut(); CLASSES], at: null_mut(), end: null_mut() }) };
}

/// The first chunk of the region: 0 before the first use.
static START: AtomicUsize = AtomicUsize::new(0);
/// Chunks used so far.
static USED: AtomicUsize = AtomicUsize::new(0);

fn new_chunk() -> *mut u8 {
    if START.load(Acquire) == 0 {
        // PROT_READ | PROT_WRITE; MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE
        let p = unsafe { mmap(null_mut(), REGION, 3, 0x2 | 0x20 | 0x4000, -1, 0) } as usize;
        if p == usize::MAX {
            return null_mut();
        }
        // Another thread may have been faster; its region serves both.
        let _ = START.compare_exchange(0, p.next_multiple_of(CHUNK), AcqRel, Acquire);
    }
    let n = USED.fetch_add(1, Relaxed);
    if (n + 2) * CHUNK > REGION { null_mut() } else { (START.load(Acquire) + n * CHUNK) as *mut u8 }
}

/// Returns chunks of the current thread to the system if all their objects have been freed by it.
pub fn release() {
    let chunk = |x: *mut u8| (x as usize & !(CHUNK - 1)) as *mut Chunk;
    LISTS.with(|p| unsafe {
        let p = &mut *p.get();
        let current = chunk(p.at);
        for (c, first) in p.free.iter().enumerate() {
            let mut x = *first;
            while !x.is_null() {
                (*chunk(x)).free += size_of_class(c);
                x = *x.cast::<*mut u8>();
            }
        }
        let empty = |x| chunk(x) != current && (*chunk(x)).filled == (*chunk(x)).free;
        for first in &mut p.free {
            let mut link: *mut *mut u8 = first;
            while !(*link).is_null() {
                let x = *link;
                if empty(x) { *link = *x.cast() } else { link = x.cast() }
            }
        }
        let start = START.load(Acquire);
        for n in 0..USED.load(Relaxed) {
            let c = (start + n * CHUNK) as *mut Chunk;
            // Those of other threads, and those returned before, have nothing in the lists here.
            if (*c).free > 0 && c != current && (*c).filled == (*c).free {
                madvise(c.cast(), CHUNK, 4); // MADV_DONTNEED
            } else if (*c).free > 0 {
                (*c).free = 0;
            }
        }
    });
}

/// The class and the size of its objects.
fn class(size: usize) -> (usize, usize) {
    if size <= 256 {
        let n = size.max(1).div_ceil(16);
        return (n - 1, n * 16);
    }
    let power = (size - 1).ilog2() as usize; // 2^power < size <= 2^(power + 1)
    let step = 1 << (power - 2);
    let n = (size - (1 << power)).div_ceil(step);
    (16 + (power - 8) * 4 + n - 1, (1 << power) + n * step)
}

fn size_of_class(c: usize) -> usize {
    if c < 16 {
        return (c + 1) * 16;
    }
    let power = 8 + (c - 16) / 4;
    (1 << power) + ((c - 16) % 4 + 1) * (1 << (power - 2))
}

unsafe impl GlobalAlloc for Pool {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.size() > MAX || l.align() > 16 {
            return System.alloc(l);
        }
        let (c, size) = class(l.size());
        let take = |p: &UnsafeCell<Lists>| {
            let p = &mut *p.get();
            let first = p.free[c];
            if !first.is_null() {
                p.free[c] = *first.cast::<*mut u8>();
                return first;
            }
            if (p.end as usize) - (p.at as usize) < size {
                if !p.at.is_null() {
                    let c = ((p.end as usize) - CHUNK) as *mut Chunk;
                    (*c).filled = p.at as usize - c as usize - size_of::<Chunk>();
                }
                let c = new_chunk();
                if c.is_null() {
                    (p.at, p.end) = (null_mut(), null_mut());
                    return null_mut();
                }
                (p.at, p.end) = (c.add(size_of::<Chunk>()), c.add(CHUNK));
            }
            let x = p.at;
            p.at = x.add(size);
            x
        };
        LISTS.try_with(take).unwrap_or(null_mut())
    }
    unsafe fn dealloc(&self, x: *mut u8, l: Layout) {
        if l.size() > MAX || l.align() > 16 {
            return System.dealloc(x, l);
        }
        let c = class(l.size()).0;
        let _ = LISTS.try_with(|p| {
            let p = &mut *p.get();
            *x.cast::<*mut u8>() = p.free[c];
            p.free[c] = x;
        });
    }
    unsafe fn realloc(&self, x: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let to = Layout::from_size_align_unchecked(new, l.align());
        if l.align() <= 16 {
            if l.size() > MAX && new > MAX {
                return System.realloc(x, l, new);
            }
            if l.size() <= MAX && new <= MAX && class(l.size()).0 == class(new).0 {
                return x;
            }
        }
        let y = self.alloc(to);
        if !y.is_null() {
            std::ptr::copy_nonoverlapping(x, y, l.size().min(new));
            self.dealloc(x, l);
        }
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_keeps_what_is_used() {
        let mut v: Vec<Box<[u64; 9]>> = (0..60_000).map(|i| Box::new([i; 9])).collect();
        v.retain(|x| x[0] % 1000 == 7 || x[0] > 50_000);
        release();
        let more: Vec<_> = (0..60_000u64).map(|i| Box::new([i; 9])).collect();
        assert!(v.iter().all(|x| x.iter().all(|y| *y == x[0])));
        assert!(more.iter().enumerate().all(|(i, x)| x[8] == i as u64));
        drop(more);
        release();
        assert_eq!(v.iter().filter(|x| x[0] > 50_000).count(), 9_999);
    }

    #[test]
    fn classes_fit() {
        let mut last = (0, 0);
        for size in 1..=MAX {
            let (c, n) = class(size);
            assert_eq!(size_of_class(c), n);
            assert!(c < CLASSES && n >= size && n % 16 == 0 && n <= size + size / 4 + 16, "{size}: {c} {n}");
            assert!((c, n) == last || (c == last.0 + 1 && n > last.1) || last.1 == 0, "{size}");
            last = (c, n);
        }
    }
}
