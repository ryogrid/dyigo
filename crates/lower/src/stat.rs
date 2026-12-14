//! Static initialisation: package variables whose initial value is known at
//! compile time. Oracle: cmd/compile/internal/staticinit.

use crate::{Lower, TE};
use dyigo_syntax::{ast::Decl, Error, Pos};
use dyigo_tir::*;

/// The variable that a field belongs to.
fn field_of_global(e: &TE) -> bool {
    match &e.kind {
        ExprKind::Field(x, _) => field_of_global(x),
        k => matches!(k, ExprKind::Global(_)),
    }
}
fn is_static(e: &TE) -> bool {
    match &e.kind {
        ExprKind::New(x) | ExprKind::ToIface(x) => is_static(x),
        ExprKind::Aggregate(v) | ExprKind::SliceLit(_, v) => v.iter().all(|x| is_static(&x.1)),
        ExprKind::Addr(x) => field_of_global(x),
        _ => e.is_const(),
    }
}

impl Lower<'_> {
    /// The value as static data, creating globals for objects it points to.
    pub(crate) fn static_data(&mut self, e: &TE) -> Option<Data> {
        // gc allocates new(T) on the heap, which testing/synctest can tell.
        let new = matches!(&e.kind, ExprKind::New(x) if matches!(x.kind, ExprKind::Zero));
        (!new && is_static(e)).then(|| self.data(e))
    }
    fn hidden(&mut self, ty: Ty, init: Data) -> GlobalId {
        self.statics += 1;
        let name = format!("{}.stmp_{}", self.package, self.statics);
        self.new_global(name, ty, init)
    }
    /// The variable and the offset of a field in it.
    fn part(&self, e: &TE) -> (GlobalId, u64) {
        match &e.kind {
            ExprKind::Global(g) => (*g, 0),
            ExprKind::Field(x, i) => {
                let (g, off) = self.part(x);
                (g, off + self.p.types.struct_layout(x.ty).0[*i as usize])
            }
            _ => unreachable!(),
        }
    }
    fn data(&mut self, e: &TE) -> Data {
        match &e.kind {
            ExprKind::Zero => Data::Zero,
            ExprKind::Bool(b) => Data::Int((*b as i64).into()),
            ExprKind::Int(i) => Data::Int(i.clone()),
            ExprKind::Float(f) => Data::Float(*f),
            ExprKind::Complex(r, i) => Data::Complex(*r, *i),
            ExprKind::Str(s) => Data::Str(s.clone()),
            ExprKind::Func(f) => Data::Func(*f),
            ExprKind::Addr(x) => match x.kind {
                ExprKind::Global(g) => Data::Addr(g),
                _ => {
                    let (g, off) = self.part(x);
                    Data::Part(g, off)
                }
            },
            ExprKind::New(x) => {
                let d = self.data(x);
                Data::Addr(self.hidden(x.ty, d))
            }
            ExprKind::Aggregate(v) => Data::Aggregate(v.iter().map(|(i, x)| (*i, self.data(x))).collect()),
            ExprKind::SliceLit(n, v) => {
                let et = self.p.types.elem(e.ty);
                let at = self.p.types.mk(Kind::Array(*n, et));
                let d = Data::Aggregate(v.iter().map(|(i, x)| (*i, self.data(x))).collect());
                Data::Slice(self.hidden(at, d), *n)
            }
            ExprKind::ToIface(x) => {
                let d = self.data(x);
                if self.p.types.is_direct(x.ty) {
                    return Data::Iface(x.ty, Box::new(d));
                }
                Data::Iface(x.ty, Box::new(Data::Addr(self.hidden(x.ty, d))))
            }
            k => unreachable!("static {k:?}"),
        }
    }

    /// WriteEmbed of cmd/compile/internal/staticdata/embed.go: the value of the variable
    /// declared at `pos`.
    pub(crate) fn embed(&mut self, p: &crate::Package, pos: Pos, files: &[(String, Vec<u8>)]) {
        let specs = p.files.iter().flat_map(|f| &f.decls).filter_map(|d| if let Decl::Var(v) = d { Some(v) } else { None });
        // Other declarations are errors that gccheck reports, also variables in functions.
        let Some(name) = specs.filter(|v| v.pos == pos).find_map(|v| v.names.first()) else { return };
        let g = self.global(self.c.info.defs[&name.pos]);
        let ty = self.p.globals[g as usize].ty;
        let is_fs = matches!(self.p.types.kind(ty), Kind::Named(n) if self.p.types.named[*n as usize].name == "embed.FS");
        let kind = self.p.types.ukind(ty).clone();
        let mut err = |msg| self.errors.push(Error { pos: name.pos, msg });
        self.p.globals[g as usize].init = match kind {
            Kind::Struct(fields) if is_fs => self.embed_files(fields[0].ty, files),
            Kind::Basic(Basic::String) | Kind::Slice(_) if files.len() > 1 => {
                return err(format!("invalid go:embed: multiple files for type {}", self.p.types.name(ty)));
            }
            Kind::Basic(Basic::String) => Data::Str(files[0].1.clone()),
            Kind::Slice(e) if self.p.types.basic(e) == Some(Basic::Uint8) => {
                let n = files[0].1.len() as i64;
                let at = self.p.types.mk(Kind::Array(n, e));
                Data::Slice(self.hidden(at, Data::Bytes(files[0].1.clone())), n)
            }
            _ => return err(format!("go:embed cannot apply to var of type {}", self.p.types.name(ty))),
        };
    }
    /// The value of embed.FS, whose only field has the type `*[]file`. The hash of each file
    /// stays zero; nothing reads it.
    fn embed_files(&mut self, ptr: Ty, files: &[(String, Vec<u8>)]) -> Data {
        // Sorted by directory, then by name; directories end in a slash.
        let mut list = std::collections::BTreeMap::new();
        for (name, data) in files {
            let mut path = name.as_str();
            let (mut entry, mut data) = (name.clone(), Data::Str(data.clone()));
            loop {
                let (dir, elem) = path.rsplit_once('/').unwrap_or((".", path));
                list.insert((dir, elem), Data::Aggregate(vec![(0, Data::Str(entry.into_bytes())), (1, data)]));
                if dir == "." {
                    break;
                }
                (path, entry, data) = (dir, format!("{dir}/"), Data::Zero);
            }
        }
        let n = list.len() as i64;
        let slice = self.p.types.elem(ptr);
        let file = self.p.types.elem(slice);
        let at = self.p.types.mk(Kind::Array(n, file));
        let array = self.hidden(at, Data::Aggregate((0..).zip(list.into_values()).collect()));
        let slice = self.hidden(slice, Data::Slice(array, n));
        Data::Aggregate(vec![(0, Data::Addr(slice))])
    }
}
