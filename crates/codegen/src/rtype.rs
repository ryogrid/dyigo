//! Type descriptors, itabs and method wrappers. The layout matches
//! crates/rt/src/types.rs.

use crate::Gen;
use dyigo_types::*;
use std::fmt::Write;

impl Gen {
    /// The symbol of the descriptor of `t`, queueing its emission.
    pub(crate) fn rtype(&mut self, t: Ty) -> String {
        let t = self.info.types.default_type(t);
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

    /// Is the interface data word of this type the value itself?
    pub(crate) fn is_direct(&self, t: Ty) -> bool {
        matches!(
            self.info.types.ukind(t),
            Kind::Pointer(_) | Kind::Map(..) | Kind::Chan(..) | Kind::Func(_) | Kind::Basic(Basic::UnsafePointer)
        )
    }

    fn emit_rtype(&mut self, t: Ty) {
        let types = &self.info.types;
        let (size, align) = types.size_align(t);
        let (mut elem, mut key, mut len) = (None, None, 0);
        let mut fields = vec![];
        let kind = match types.ukind(t).clone() {
            Kind::Basic(Basic::String) => 24,
            Kind::Basic(Basic::UnsafePointer) => 26,
            Kind::Basic(b) => b as u32 + 1,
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
            Kind::Invalid | Kind::Named(_) | Kind::Tuple(_) => unreachable!("descriptor for {}", types.name(t)),
        };
        let flags = !types.has_pointers(t) as u32
            | (self.is_direct(t) as u32) << 1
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
                f.push(format!("{{ptr, i64, i64}} {{ptr {t}, i64 {off}, i64 {}}}", (field.name == "_") as u8));
            }
            fptr = self.fresh("fields");
            writeln!(self.out, "{fptr} = private constant [{nfields} x {{ptr, i64, i64}}] [{}]", f.join(", ")).unwrap();
        }
        let methods: Vec<(String, Ty, String)> = if let Kind::Interface(m) = self.info.types.ukind(t).clone() {
            m.into_iter().map(|(n, s)| (n, s, "null".to_string())).collect()
        } else {
            let set = self.method_set(t);
            set.into_iter()
                .map(|(n, s)| {
                    let w = self.wrapper(t, &n);
                    (n, s, w)
                })
                .collect()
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

    /// Names and signatures of all methods callable on a value of type `t`
    /// stored in an interface, sorted by name.
    fn method_set(&self, t: Ty) -> Vec<(String, Ty)> {
        let types = &self.info.types;
        let mut names = std::collections::BTreeSet::new();
        let (mut work, mut seen) = (vec![t], std::collections::HashSet::new());
        while let Some(t) = work.pop() {
            let t = match types.kind(t) {
                Kind::Pointer(e) => *e,
                _ => t,
            };
            if !seen.insert(t) {
                continue;
            }
            if let Some(n) = types.as_named(t) {
                names.extend(n.methods.iter().map(|m| m.name.clone()));
            }
            match types.ukind(t) {
                Kind::Struct(f) => work.extend(f.iter().filter(|f| f.embedded).map(|f| f.ty)),
                Kind::Interface(m) => names.extend(m.iter().map(|m| m.0.clone())),
                _ => {}
            }
        }
        names
            .into_iter()
            .filter_map(|n| match self.info.find(t, &n) {
                Some((Selection { kind: SelKind::Method { ptr_recv: true, .. }, .. }, _, false)) | None => None,
                Some((Selection { kind: SelKind::Field, .. }, ..)) => None,
                Some((_, sig, _)) => Some((n, sig)),
            })
            .collect()
    }

    /// A function calling method `name` of `t` with the interface data word as receiver.
    pub(crate) fn wrapper(&mut self, t: Ty, name: &str) -> String {
        if let Some(w) = self.wrappers.get(&(t, name.to_string())) {
            return w.clone();
        }
        let symbol = self.fresh("wrap");
        self.wrappers.insert((t, name.to_string()), symbol.clone());
        let (sel, sig, _) = self.info.find(t, name).unwrap();
        let Kind::Func(s) = self.info.types.kind(sig).clone() else { unreachable!() };
        let mut params = vec![Basic::UnsafePointer.ty()];
        params.extend(&s.params);
        let sym = symbol.clone();
        self.synth(&symbol, &params, &s.results, |g| {
            if let SelKind::Method { obj, .. } = sel.kind {
                let ObjKind::Func(i) = g.info.objs[obj as usize].kind else { unreachable!() };
                let f = &g.info.funcs[i as usize];
                if g.info.recovers.contains(&f.decl.pos) {
                    let target = format!("@{:?}", f.symbol);
                    g.emit(&format!("call void @rt_defer_forward(ptr {sym}, ptr {target})"));
                }
            }
            let recv = if g.is_direct(t) { "%p0".to_string() } else { g.load(t, "%p0") };
            let mut c = g.method_target(&recv, t, None, &sel);
            c.args.extend((1..params.len()).map(|i| format!("%p{i}")));
            c.tys.extend(&s.params);
            g.forward(&c, &s.results);
        });
        symbol
    }

    /// The itab of concrete type `t` for a non-empty interface.
    pub(crate) fn itab(&mut self, iface: Ty, t: Ty) -> String {
        let iu = self.info.types.under(iface);
        if let Some(s) = self.itabs.get(&(iu, t)) {
            return s.clone();
        }
        let name = self.fresh("itab");
        self.itabs.insert((iu, t), name.clone());
        let Kind::Interface(m) = self.info.types.kind(iu).clone() else { unreachable!() };
        let mut v = vec![format!("ptr {}", self.rtype(t))];
        for (n, _) in &m {
            v.push(format!("ptr {}", self.wrapper(t, n)));
        }
        writeln!(self.out, "{name} = internal constant [{} x ptr] [{}]", v.len(), v.join(", ")).unwrap();
        name
    }
}
