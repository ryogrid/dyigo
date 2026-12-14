//! Port of types2/gcsizes.go and of what is needed of sizes.go, for amd64.
//! Sizes and offsets are -1 if a type is too large.

use crate::types::*;

const WORD_SIZE: i64 = 8;
const MAX_ALIGN: i64 = 8;

/// The smallest y >= x with y % a == 0; negative on overflow.
fn align(x: i64, a: i64) -> i64 {
    debug_assert!(x >= 0 && (1..=8).contains(&a) && a & (a - 1) == 0);
    x.wrapping_add(a - 1) & !(a - 1)
}

impl Checker {
    /// At least 1. Not for types whose size depends on type parameters.
    pub fn alignof(&mut self, t: Ty) -> i64 {
        let u = self.underlying(t);
        match self.ty(u) {
            Type::Array { elem, .. } => {
                let elem = *elem;
                return self.alignof(elem);
            }
            Type::Struct { fields, .. } => {
                let fields = fields.clone();
                if fields.is_empty() && self.is_sync_atomic_align64(t) {
                    return 8;
                }
                return fields.iter().map(|f| self.alignof(self.obj_type(*f))).max().unwrap_or(1);
            }
            // These are like structs of words.
            Type::Slice(_) | Type::Interface(_) => return WORD_SIZE,
            Type::Basic(k, _) if k.info() & IS_STRING != 0 => return WORD_SIZE,
            _ => {}
        }
        let mut a = self.sizeof(t);
        if a < 1 {
            return 1;
        }
        // complex{64,128} are aligned like [2]float{32,64}.
        if self.is_complex(t) {
            a /= 2;
        }
        a.min(MAX_ALIGN)
    }
    /// The empty struct type sync/atomic.align64 makes a struct 64-bit aligned.
    fn is_sync_atomic_align64(&mut self, t: Ty) -> bool {
        let n = self.as_named(t);
        if n.is_nil() {
            return false;
        }
        let o = self.obj(self.named_obj(n));
        &*o.name == "align64" && matches!(&*self.package(o.pkg).path, "sync/atomic" | "internal/runtime/atomic")
    }
    /// The offsets of struct fields.
    pub fn offsetsof(&mut self, fields: &[ObjId]) -> Vec<i64> {
        let mut offs = 0i64;
        let mut offsets = vec![];
        for f in fields {
            if offs < 0 {
                offsets.push(-1); // all remaining offsets are too large
                continue;
            }
            let t = self.obj_type(*f);
            offs = align(offs, self.alignof(t));
            offsets.push(offs);
            let size = self.sizeof(t);
            offs = if size >= 0 && offs >= 0 { offs.wrapping_add(size) } else { -1 };
        }
        offsets
    }
    /// The offset of the field with index path `index` in `t`. All embedded
    /// fields on the path must be structs.
    pub fn offsetof(&mut self, mut t: Ty, index: &[usize]) -> i64 {
        let mut offs = 0i64;
        for i in index {
            let u = self.underlying(t);
            let Type::Struct { fields, .. } = self.ty(u) else { panic!("not a struct") };
            let fields = fields.clone();
            let d = self.offsetsof(&fields)[*i];
            if d < 0 {
                return -1;
            }
            offs = offs.wrapping_add(d);
            if offs < 0 {
                return -1;
            }
            t = self.obj_type(fields[*i]);
        }
        offs
    }
    pub fn sizeof(&mut self, t: Ty) -> i64 {
        use BasicKind::*;
        let u = self.underlying(t);
        match self.ty(u) {
            Type::Basic(k, _) => match k {
                Bool | Int8 | Uint8 => 1,
                Int16 | Uint16 => 2,
                Int32 | Uint32 | Float32 => 4,
                Int64 | Uint64 | Float64 | Complex64 => 8,
                Complex128 => 16,
                String => WORD_SIZE * 2,
                _ => WORD_SIZE,
            },
            Type::Array { len, elem } => {
                let (n, elem) = (*len, *elem);
                if n <= 0 {
                    return 0;
                }
                match self.sizeof(elem) {
                    size if size < 0 => -1,
                    size => size.checked_mul(n).unwrap_or(-1),
                }
            }
            Type::Slice(_) => WORD_SIZE * 3,
            Type::Struct { fields, .. } => {
                let fields = fields.clone();
                let Some(last) = fields.last() else { return 0 };
                let offs = self.offsetsof(&fields)[fields.len() - 1];
                let mut size = self.sizeof(self.obj_type(*last));
                if offs < 0 || size < 0 {
                    return -1;
                }
                // The last field of a non-zero-sized struct must not have size 0.
                if offs > 0 && size == 0 {
                    size = 1;
                }
                let end = offs.wrapping_add(size);
                if end < 0 {
                    return -1;
                }
                align(end, self.alignof(u)).max(-1)
            }
            Type::Interface(_) => WORD_SIZE * 2,
            _ => WORD_SIZE,
        }
    }
}
