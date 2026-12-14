//! Type descriptors and itabs. The layout matches
//! crates/rt/src/types.rs.

use crate::Emit;
use dyigo_tir::*;
use std::fmt::Write;

impl Emit {
    /// The symbol of the descriptor of `t`, queueing its emission.
    pub(crate) fn rtype(&mut self, t: Ty) -> String {
        if let Some(s) = self.rtypes.get(&t) {
            return s.clone();
        }
        let name = format!("@type.{t}");
        self.rtypes.insert(t, name.clone());
        self.rtype_queue.push(t);
        name
    }

    pub(crate) fn flush_rtypes(&mut self) {
        while let Some(t) = self.rtype_queue.pop() {
            self.emit_rtype(t);
        }
    }

    fn emit_rtype(&mut self, t: Ty) {
        let types = &self.p.types;
        let (size, align) = types.size_align(t);
        let (mut elem, mut key, mut len) = (None, None, 0);
        let mut fields = vec![];
        let kind = match types.ukind(t).clone() {
            Kind::Basic(Basic::String) => 24,
            Kind::Basic(Basic::UnsafePointer) => 26,
            Kind::Basic(b) => b as u32 + 1, // numbered as in internal/abi
            Kind::Array(n, e) => {
                (elem, len) = (Some(e), n);
                17
            }
            Kind::Chan(_, e) => {
                elem = Some(e);
                18
            }
            Kind::Func(_) => 19,
            Kind::Interface(_) => 20,
            Kind::Map(k, v) => {
                (key, elem) = (Some(k), Some(v));
                21
            }
            Kind::Pointer(e) => {
                elem = Some(e);
                22
            }
            Kind::Slice(e) => {
                elem = Some(e);
                23
            }
            Kind::Struct(f) => {
                let offs = types.struct_layout(t).0;
                fields = f.into_iter().zip(offs).collect();
                25
            }
            Kind::Invalid | Kind::Named(_) => unreachable!("descriptor for {}", types.name(t)),
        };
        let flags = !types.has_pointers(t) as u32
            | (types.is_direct(t) as u32) << 1
            | (types.as_named(t).is_some() as u32) << 2
            | (types.comparable(t) as u32) << 3;
        let name = types.name(t);
        let nlen = name.len();
        let name = self.bytes(name.as_bytes());
        let elem = elem.map_or("null".to_string(), |t| self.rtype(t));
        let key = key.map_or("null".to_string(), |t| self.rtype(t));

        let nfields = fields.len();
        let mut fptr = "null".to_string();
        if nfields > 0 {
            let mut f = vec![];
            for (field, off) in &fields {
                let t = self.rtype(field.ty);
                f.push(format!("{{ptr, i64, i64}} {{ptr {t}, i64 {off}, i64 {}}}", (types::unqualified(&field.name) == "_") as u8));
            }
            fptr = self.fresh("fields");
            writeln!(self.out, "{fptr} = private constant [{nfields} x {{ptr, i64, i64}}] [{}]", f.join(", ")).unwrap();
        }
        let methods: Vec<(String, Ty, String)> = if let Kind::Interface(m) = self.p.types.ukind(t).clone() {
            m.into_iter().map(|(n, s)| (n, s, "null".to_string())).collect()
        } else {
            let table = self.p.methods.get(&t).cloned().unwrap_or_default();
            table.into_iter().map(|m| (m.name, m.sig, self.symbol(m.func))).collect()
        };
        let nm = methods.len();
        let mut mptr = "null".to_string();
        if nm > 0 {
            let mut m = vec![];
            for (n, s, w) in &methods {
                let (p, s) = (self.bytes(n.as_bytes()), self.rtype(*s));
                m.push(format!("{{ptr, i64, ptr, ptr}} {{ptr {p}, i64 {}, ptr {s}, ptr {w}}}", n.len()));
            }
            mptr = self.fresh("methods");
            writeln!(self.out, "{mptr} = private constant [{nm} x {{ptr, i64, ptr, ptr}}] [{}]", m.join(", ")).unwrap();
        }
        writeln!(
            self.out,
            "@type.{t} = internal constant {{i64, i8, i8, i16, i32, ptr, i64, ptr, ptr, i64, ptr, ptr, i64}} \
             {{i64 {size}, i8 {kind}, i8 {flags}, i16 {align}, i32 {nfields}, ptr {name}, i64 {nlen}, ptr {elem}, \
             ptr {key}, i64 {len}, ptr {fptr}, ptr {mptr}, i64 {nm}}}"
        )
        .unwrap();
    }

    /// The itab of concrete type `t` for a non-empty interface.
    pub(crate) fn itab(&mut self, iface: Ty, t: Ty) -> String {
        let iu = self.p.types.under(iface);
        if let Some(s) = self.itabs.get(&(iu, t)) {
            return s.clone();
        }
        let name = self.fresh("itab");
        self.itabs.insert((iu, t), name.clone());
        let Kind::Interface(m) = self.p.types.kind(iu).clone() else { unreachable!() };
        let mut v = vec![format!("ptr {}", self.rtype(t))];
        for (n, _) in &m {
            let table = self.p.methods.get(&t).map_or(&[][..], |v| &v[..]);
            let f = table.iter().find(|x| x.name == *n).unwrap_or_else(|| panic!("{} lacks method {n}", self.p.types.name(t)));
            v.push(format!("ptr {}", self.symbol(f.func)));
        }
        writeln!(self.out, "{name} = internal constant [{} x ptr] [{}]", v.len(), v.join(", ")).unwrap();
        name
    }
}
