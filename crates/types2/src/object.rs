//! Port of types2/object.go: what is not plain data. Printing is in typestring.rs.

use crate::store::is_exported;
use crate::types::*;
use std::cmp::Ordering;

impl Checker {
    /// Exported name, or name qualified by package path (`Id`).
    pub fn obj_id(&self, o: ObjId) -> String {
        let o = self.obj(o);
        if is_exported(&o.name) {
            return o.name.to_string();
        }
        let path = if o.pkg.is_some() && !self.package(o.pkg).path.is_empty() { &self.package(o.pkg).path } else { "_" };
        format!("{path}.{}", o.name)
    }
    pub fn same_id(&self, o: ObjId, pkg: PkgId, name: &str, fold_case: bool) -> bool {
        let o = self.obj(o);
        if fold_case && o.name.to_lowercase() == name.to_lowercase() {
            return true;
        }
        *o.name == *name && (is_exported(name) || self.same_pkg(o.pkg, pkg))
    }
    /// Orders exported before others, then by name, then by package path.
    pub fn obj_cmp(&self, a: ObjId, b: ObjId) -> Ordering {
        let (x, y) = (self.obj(a), self.obj(b));
        let (ex, ey) = (is_exported(&x.name), is_exported(&y.name));
        ey.cmp(&ex).then_with(|| x.name.cmp(&y.name)).then_with(|| {
            if ex { Ordering::Equal } else { self.package(x.pkg).path.cmp(&self.package(y.pkg).path) }
        })
    }
    /// `TypeName.IsAlias`
    pub fn is_alias(&self, o: ObjId) -> bool {
        let obj = self.obj(o);
        match self.ty(obj.typ) {
            Type::Nil => false,
            Type::Basic(_, name) => {
                obj.pkg != self.unsafe_pkg && (obj.pkg.is_some() || **name != *obj.name || obj.typ == BYTE || obj.typ == RUNE)
            }
            Type::Named(n) => o != n.obj,
            Type::TypeParam(p) => o != p.obj,
            _ => true,
        }
    }
    pub fn has_ptr_recv(&self, f: ObjId) -> bool {
        let ObjKind::Func { has_ptr_recv, .. } = self.obj(f).kind else { panic!("not a function") };
        if let Type::Signature(s) = self.ty(self.obj(f).typ) {
            if s.recv.is_some() {
                return matches!(self.ty(self.skip_alias(self.obj(s.recv).typ)), Type::Pointer(_));
            }
        }
        // Before type checking, the syntax decides.
        has_ptr_recv
    }
    /// Looks through aliases that are already resolved.
    pub fn skip_alias(&self, t: Ty) -> Ty {
        match self.ty(t) {
            Type::Alias(a) if a.actual.is_some() => a.actual,
            _ => t,
        }
    }
}
