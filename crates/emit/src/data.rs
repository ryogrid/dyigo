//! Static data as LLVM constants.

use crate::{global_name, Emit};
use dyigo_tir::*;

impl Emit {
    /// Type and initialiser of a global. Arrays with a long zero tail are split,
    /// so that the tail takes no space in the IR.
    pub(crate) fn global_init(&mut self, globals: &[Global], t: Ty, d: &Data) -> (String, String) {
        if let (Data::Aggregate(parts), Kind::Array(n, e)) = (d, self.p.types.ukind(t).clone()) {
            let used = parts.iter().map(|p| p.0 + 1).max().unwrap_or(0);
            if n > 1024 && used < n / 2 {
                let head = self.p.types.mk(Kind::Array(used, e));
                let h = self.data(globals, head, d);
                let (ht, et) = (self.llty(head), self.llty(e));
                let tail = format!("[{} x {et}]", n - used);
                return (format!("{{{ht}, {tail}}}"), format!("{{{ht} {h}, {tail} zeroinitializer}}"));
            }
        }
        (self.llty(t), self.data(globals, t, d))
    }

    pub(crate) fn data(&mut self, globals: &[Global], t: Ty, d: &Data) -> String {
        match d {
            Data::Zero => "zeroinitializer".into(),
            Data::Int(i) => i.to_string(),
            Data::Float(f) => hex(*f),
            Data::Complex(r, i) => {
                let part = if self.p.types.basic(t) == Some(Basic::Complex64) { "float" } else { "double" };
                format!("{{{part} {}, {part} {}}}", hex(*r), hex(*i))
            }
            Data::Str(s) => {
                let p = self.bytes(s);
                format!("{{ptr {p}, i64 {}}}", s.len())
            }
            Data::Bytes(b) => format!("c\"{}\"", crate::escape(b)),
            Data::Addr(g) if self.p.types.size_align(globals[*g as usize].ty).0 == 0 => "@rt_zerobase".into(),
            Data::Addr(g) => global_name(&globals[*g as usize]),
            Data::Part(g, off) => format!("getelementptr (i8, ptr {}, i64 {off})", global_name(&globals[*g as usize])),
            Data::Func(f) => self.static_closure(*f),
            Data::Slice(g, n) => format!("{{ptr {}, i64 {n}, i64 {n}}}", global_name(&globals[*g as usize])),
            Data::Iface(ty, word) => {
                let w = if self.p.types.is_empty_interface(t) { self.rtype(*ty) } else { self.itab(t, *ty) };
                // The word is the only part of the value that is not empty.
                let (mut ty, mut word) = (*ty, &**word);
                while let Data::Aggregate(parts) = word {
                    let part = |i: i64| match self.p.types.ukind(ty) {
                        Kind::Struct(f) => f[i as usize].ty,
                        _ => self.p.types.elem(ty),
                    };
                    let full = parts.iter().map(|(i, d)| (part(*i), d)).find(|p| self.p.types.size_align(p.0).0 > 0);
                    (ty, word) = full.unwrap_or((ty, &Data::Zero));
                }
                let d = self.data(globals, ty, word);
                format!("{{ptr {w}, ptr {}}}", crate::null(&d))
            }
            Data::Aggregate(parts) => {
                let (tys, array): (Vec<Ty>, bool) = match self.p.types.ukind(t) {
                    Kind::Array(n, e) => (vec![*e; *n as usize], true),
                    Kind::Struct(f) => (f.iter().map(|f| f.ty).collect(), false),
                    k => unreachable!("aggregate of {k:?}"),
                };
                let mut vals = vec!["zeroinitializer".to_string(); tys.len()];
                for (i, d) in parts {
                    vals[*i as usize] = self.data(globals, tys[*i as usize], d);
                }
                let mut v: Vec<_> = tys.iter().zip(vals).map(|(t, v)| format!("{} {v}", self.llty(*t))).collect();
                if array {
                    return format!("[{}]", v.join(", "));
                }
                // Padding after a trailing zero-size field, see `llty`.
                if self.p.types.size_align(t).0 > 0 && tys.last().is_some_and(|t| self.p.types.size_align(*t).0 == 0) {
                    v.push("i8 0".into());
                }
                format!("{{{}}}", v.join(", "))
            }
        }
    }
}

/// LLVM writes both float and double constants as the bits of a double.
pub(crate) fn hex(f: f64) -> String {
    format!("0x{:016X}", f.to_bits())
}
