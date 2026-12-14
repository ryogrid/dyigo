//! Numbers read from memory byte by byte: one load in place of a tree like
//! `uint32(b[0]) | uint32(b[1])<<8 | ...`. LLVM finds these only while nothing else has changed the
//! tree. Oracle: cmd/compile/internal/ssa/memcombine.go.

use crate::Emit;
use dyigo_tir::*;

/// An index as a variable part and a constant.
fn split(i: &Expr) -> (Option<&Expr>, i64) {
    let int = |e: &Expr| match &e.kind {
        ExprKind::Int(n) => i64::try_from(n).ok(),
        _ => None,
    };
    if let Some(n) = int(i) {
        return (None, n);
    }
    if let ExprKind::Binary(BinOp::Add, a, b) = &i.kind {
        if let Some(n) = int(b) {
            return (Some(a), n);
        }
        if let Some(n) = int(a) {
            return (Some(b), n);
        }
    }
    (Some(i), 0)
}

/// Have the expressions the same value, if nothing happens in between?
fn same(a: &Expr, b: &Expr) -> bool {
    use ExprKind::*;
    a.ty == b.ty && match (&a.kind, &b.kind) {
        (Var(x), Var(y)) => x == y,
        (Global(x), Global(y)) => x == y,
        (Int(x), Int(y)) => x == y,
        (Field(x, i), Field(y, j)) => i == j && same(x, y),
        (Deref(x), Deref(y)) | (Convert(x), Convert(y)) => same(x, y),
        (Binary(o, x, y), Binary(p, v, w)) => o == p && same(x, v) && same(y, w),
        _ => false,
    }
}

impl Emit {
    /// The bytes that `e` is put together from, in the order of evaluation, and their shifts.
    fn bytes_of<'a>(&self, e: &'a Expr, shift: u64, out: &mut Vec<(&'a Expr, u64)>) -> bool {
        match &e.kind {
            ExprKind::Binary(BinOp::Or | BinOp::Add | BinOp::Xor, a, b) => self.bytes_of(a, shift, out) && self.bytes_of(b, shift, out),
            ExprKind::Binary(BinOp::Shl, a, n) => match &n.kind {
                ExprKind::Int(n) => u64::try_from(n).is_ok_and(|n| n < 64 && self.bytes_of(a, shift + n, out)),
                _ => false,
            },
            ExprKind::Convert(x) => {
                let byte = self.p.types.basic(x.ty) == Some(Basic::Uint8) && matches!(x.kind, ExprKind::Index(..));
                // Nothing must be lost on the way.
                let wide = self.p.types.is_integer(e.ty) && self.p.types.size_align(e.ty).0 * 8 >= shift + 8;
                if byte && wide {
                    out.push((x, shift));
                }
                byte && wide && out.len() <= 8
            }
            _ => false,
        }
    }

    /// The value of `e`, if it is made of 2, 4 or 8 bytes that follow each other.
    pub(crate) fn combined(&mut self, e: &Expr) -> Option<String> {
        let mut bytes = vec![];
        if !self.p.types.is_integer(e.ty) || !self.bytes_of(e, 0, &mut bytes) || ![2, 4, 8].contains(&bytes.len()) {
            return None;
        }
        let n = bytes.len() as i64;
        let size = self.p.types.size_align(e.ty).0;
        let mut parts = vec![];
        for (x, shift) in &bytes {
            let ExprKind::Index(base, i) = &x.kind else { unreachable!() };
            parts.push((&**base, i.ty, split(i), *shift));
        }
        let (base, ty, (var, _), _) = parts[0];
        let least = parts.iter().map(|p| p.2.1).min()?;
        let fits = |p: &(&Expr, Ty, (Option<&Expr>, i64), u64)| {
            p.1 == ty && same(p.0, base) && match (var, p.2.0) {
                (None, None) => true,
                (Some(a), Some(b)) => same(a, b),
                _ => false,
            }
        };
        let place = |p: &(&Expr, Ty, (Option<&Expr>, i64), u64)| p.2.1.wrapping_sub(least);
        // The places of all bytes are different if their shifts are.
        let little = parts.iter().all(|p| p.3 as i64 == 8 * place(p));
        let big = parts.iter().all(|p| p.3 as i64 == 8 * (n - 1 - place(p)));
        if size > 8 || !parts.iter().all(fits) || !(little || big) {
            return None;
        }
        let mut seen: Vec<_> = parts.iter().map(place).collect();
        seen.sort();
        if seen != (0..n).collect::<Vec<_>>() {
            return None;
        }
        // With all checks.
        let mut from = String::new();
        for ((x, _), p) in bytes.iter().zip(&parts) {
            let a = self.addr(x);
            if place(p) == 0 {
                from = a;
            }
        }
        let bits = 8 * n;
        let mut v = self.val(&format!("load i{bits}, ptr {from}, align 1"));
        if big {
            v = self.val(&format!("call i{bits} @llvm.bswap.i{bits}(i{bits} {v})"));
        }
        Some(if size as i64 * 8 > bits { self.val(&format!("zext i{bits} {v} to i{}", size * 8)) } else { v })
    }
}
