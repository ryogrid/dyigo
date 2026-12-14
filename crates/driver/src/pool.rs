//! The allocator of the compiler: free lists by size in each thread. A compiler makes very many
//! small objects and strings, for which malloc takes a sixth of the time.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;

const CHUNK: usize = 1 << 20;
/// Larger objects come from the system.
const MAX: usize = 4 << 10;
/// Classes are 16 bytes apart up to 256 bytes, then four for each power of two.
const CLASSES: usize = 16 + 4 * 4;

pub struct Pool;

struct Lists {
    free: [*mut u8; CLASSES],
    /// The rest of the current chunk.
    at: *mut u8,
    end: *mut u8,
}

thread_local! {
    static LISTS: UnsafeCell<Lists> = const { UnsafeCell::new(Lists { free: [null_mut(); CLASSES], at: null_mut(), end: null_mut() }) };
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
                p.at = System.alloc(Layout::from_size_align_unchecked(CHUNK, 16));
                if p.at.is_null() {
                    p.end = null_mut();
                    return null_mut();
                }
                p.end = p.at.add(CHUNK);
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
    fn classes_fit() {
        let mut last = (0, 0);
        for size in 1..=MAX {
            let (c, n) = class(size);
            assert!(c < CLASSES && n >= size && n % 16 == 0 && n <= size + size / 4 + 16, "{size}: {c} {n}");
            assert!((c, n) == last || (c == last.0 + 1 && n > last.1) || last.1 == 0, "{size}");
            last = (c, n);
        }
    }
}
