//! Generation 1 maps: entries in insertion order plus an index table, all in GC
//! memory. Replaced by internal/runtime/maps in M3.

use crate::gc::{alloc_raw, random};
use crate::types::*;
use std::ptr::{copy_nonoverlapping, null_mut, write_bytes};

#[repr(C)]
pub struct Map {
    pub count: i64,
    ty: *const RType,
    entries: *mut u8,
    /// Entry number + 1 by hash; 0 is empty. Deleted entries keep their slot.
    index: *mut u32,
    used: usize,
    cap: usize,
    mask: usize,
    seed: u64,
    writing: bool,
    /// Counts calls of clear, which end iterations over older arrays.
    clears: u32,
}

/// An entry is {hash, live, key, value}.
struct Layout {
    key: *const RType,
    elem: *const RType,
    val_off: usize,
    size: usize,
}
unsafe fn layout(t: *const RType) -> Layout {
    let (key, elem) = ((*t).key, (*t).elem);
    let val_off = (16 + (*key).size as usize).next_multiple_of(8);
    Layout { key, elem, val_off, size: (val_off + (*elem).size as usize).next_multiple_of(8) }
}

#[no_mangle]
pub unsafe extern "C" fn rt_makemap(t: *const RType, hint: i64) -> *mut Map {
    let m: *mut Map = alloc_raw(size_of::<Map>(), false).cast();
    (*m).ty = t;
    (*m).seed = random();
    if hint > 8 {
        resize(m, (hint as usize).min(1 << 24));
    }
    m
}

unsafe fn find(m: *mut Map, l: &Layout, key: *const u8, h: u64) -> *mut u8 {
    if (*m).cap == 0 {
        return null_mut();
    }
    let mut i = h as usize & (*m).mask;
    loop {
        let x = *(*m).index.add(i);
        if x == 0 {
            return null_mut();
        }
        let e = (*m).entries.add((x as usize - 1) * l.size);
        if *e.cast::<u64>() == h && *e.add(8) != 0 && rt_eq(l.key, e.add(16), key) {
            return e;
        }
        i = (i + 1) & (*m).mask;
    }
}

unsafe fn insert_index(m: *mut Map, h: u64, n: usize) {
    let mut i = h as usize & (*m).mask;
    while *(*m).index.add(i) != 0 {
        i = (i + 1) & (*m).mask;
    }
    *(*m).index.add(i) = n as u32 + 1;
}

/// Rebuilds with room for `cap` entries, dropping deleted ones. Iterators keep
/// the old array.
unsafe fn resize(m: *mut Map, cap: usize) {
    let l = layout((*m).ty);
    let slots = (cap * 2).next_power_of_two();
    let noscan = (*l.key).flags & (*l.elem).flags & F_NOPTR != 0;
    let entries = alloc_raw(cap * l.size, noscan);
    let index: *mut u32 = alloc_raw(slots * 4, true).cast();
    let (old, used) = ((*m).entries, (*m).used);
    (*m).entries = entries;
    (*m).index = index;
    (*m).mask = slots - 1;
    (*m).cap = cap;
    (*m).used = 0;
    for i in 0..used {
        let e = old.add(i * l.size);
        if *e.add(8) != 0 {
            copy_nonoverlapping(e, entries.add((*m).used * l.size), l.size);
            insert_index(m, *e.cast::<u64>(), (*m).used);
            (*m).used += 1;
        }
    }
}

/// Pointer to the value for `key`, or null.
#[no_mangle]
pub unsafe extern "C" fn rt_mapget(t: *const RType, m: *mut Map, key: *const u8) -> *mut u8 {
    let l = layout(t);
    // Hash first: an unhashable key panics even on an empty or nil map.
    let h = hash(l.key, key, if m.is_null() { 0 } else { (*m).seed });
    if m.is_null() {
        return null_mut();
    }
    if (*m).writing {
        crate::fatal("concurrent map read and map write");
    }
    let e = find(m, &l, key, h);
    if e.is_null() { e } else { e.add(l.val_off) }
}

/// Pointer to the value for `key`, inserting a zero value if absent.
#[no_mangle]
pub unsafe extern "C" fn rt_mapassign(t: *const RType, m: *mut Map, key: *const u8) -> *mut u8 {
    if m.is_null() {
        crate::panic::throw_value("assignment to entry in nil map".into());
    }
    let l = layout(t);
    let h = hash(l.key, key, (*m).seed);
    if std::mem::replace(&mut (*m).writing, true) {
        crate::fatal("concurrent map writes");
    }
    let mut e = find(m, &l, key, h);
    if e.is_null() {
        if (*m).used == (*m).cap {
            let live = (*m).count as usize;
            resize(m, if live * 2 > (*m).cap { (live * 2).max(8) } else { (*m).cap.max(8) });
        }
        e = (*m).entries.add((*m).used * l.size);
        *e.cast::<u64>() = h;
        *e.add(8) = 1;
        insert_index(m, h, (*m).used);
        (*m).used += 1;
        (*m).count += 1;
    }
    // Also overwrites an equal key: +0 and -0 differ.
    copy_nonoverlapping(key, e.add(16), (*l.key).size as usize);
    (*m).writing = false;
    e.add(l.val_off)
}

#[no_mangle]
pub unsafe extern "C" fn rt_mapdelete(t: *const RType, m: *mut Map, key: *const u8) {
    let l = layout(t);
    let h = hash(l.key, key, if m.is_null() { 0 } else { (*m).seed });
    if m.is_null() {
        return;
    }
    let e = find(m, &l, key, h);
    if !e.is_null() {
        // The hash stays so that probing continues past this entry.
        write_bytes(e.add(8), 0, l.size - 8);
        (*m).count -= 1;
    }
}
#[no_mangle]
pub unsafe extern "C" fn rt_mapclear(m: *mut Map) {
    if !m.is_null() {
        let l = layout((*m).ty);
        for i in 0..(*m).used {
            write_bytes((*m).entries.add(i * l.size + 8), 0, l.size - 8);
        }
        (*m).clears += 1;
        (*m).count = 0;
        (*m).used = 0;
        (*m).cap = 0;
        (*m).entries = null_mut();
        (*m).index = null_mut();
    }
}

#[repr(C)]
pub struct Iter {
    m: *mut Map,
    entries: *mut u8,
    start: usize,
    pos: usize,
    /// Entries of the snapshot once the map has moved on to a new array.
    used: usize,
    wrapped: bool,
    clears: u32,
    pub key: *const u8,
    pub val: *const u8,
}

#[no_mangle]
pub unsafe extern "C" fn rt_mapiter(it: *mut Iter, m: *mut Map) {
    *it = Iter { m, entries: null_mut(), start: 0, pos: 0, used: 0, wrapped: false, clears: 0, key: null_mut(), val: null_mut() };
    if !m.is_null() && (*m).count > 0 {
        (*it).entries = (*m).entries;
        (*it).clears = (*m).clears;
        (*it).used = (*m).used;
        (*it).start = random() as usize % (*m).used;
        (*it).pos = (*it).start;
    }
}

/// Advances; returns false at the end.
#[no_mangle]
pub unsafe extern "C" fn rt_mapnext(it: *mut Iter) -> bool {
    let it = &mut *it;
    if it.entries.is_null() {
        return false;
    }
    let m = it.m;
    if (*m).clears != it.clears {
        return false;
    }
    let l = layout((*m).ty);
    loop {
        let same = (*m).entries == it.entries;
        if same {
            it.used = (*m).used;
        }
        if !it.wrapped && it.pos >= it.used {
            it.wrapped = true;
            it.pos = 0;
        }
        if it.wrapped && it.pos >= it.start {
            return false;
        }
        let e = it.entries.add(it.pos * l.size);
        it.pos += 1;
        if *e.add(8) == 0 {
            continue;
        }
        it.key = e.add(16);
        it.val = e.add(l.val_off);
        if !same && rt_eq(l.key, it.key, it.key) {
            // The map was rebuilt: the entry may have changed or gone.
            let cur = find(m, &l, it.key, *e.cast::<u64>());
            if cur.is_null() {
                continue;
            }
            it.key = cur.add(16);
            it.val = cur.add(l.val_off);
        }
        return true;
    }
}
