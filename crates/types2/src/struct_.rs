//! Port of types2/struct.go.

use crate::check::ObjSet;
use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;

impl Checker {
    pub fn struct_type(&mut self, list: &'static [Field]) -> Ty {
        let mut fields = vec![];
        // Empty if no field has a tag.
        let mut tags: Vec<String> = vec![];
        let mut fset = ObjSet::default();
        let mut typ = Ty::NIL;
        for (i, f) in list.iter().enumerate() {
            // Fields declared together share a type expression.
            if i == 0 || f.ty.id != list[i - 1].ty.id {
                typ = self.var_type(&f.ty);
            }
            let tag = f.tag.as_ref().map_or(String::new(), |t| String::from_utf8_lossy(t).into_owned());
            if !tag.is_empty() && tags.is_empty() {
                tags.resize(fields.len(), String::new());
            }
            let has_tags = !tags.is_empty() || !tag.is_empty();

            let fld = self.new_field(f.name.pos, self.pkg, &f.name.name, typ, f.embedded);
            if f.name.name == "_" || self.declare_in_set(&mut fset, f.name.pos, fld) {
                fields.push(fld);
                if has_tags {
                    tags.push(tag);
                }
                self.record_def(&f.name, fld);
            }
            if f.embedded {
                // The parser ensures the form T or *T. The underlying type may
                // be incomplete here, so the remaining checks come later.
                let pos = f.ty.start();
                self.later(move |c| c.check_embedded(pos, typ));
            }
        }
        self.new_type(Type::Struct { fields: fields.into(), tags: tags.into() })
    }

    fn check_embedded(&mut self, pos: Pos, typ: Ty) {
        let (t, is_ptr) = self.deref(typ);
        let u = self.underlying(t);
        let is_tparam = self.is_type_param(t);
        let msg = match self.ty(u) {
            Type::Basic(BasicKind::UnsafePointer, _) => "embedded field type cannot be unsafe.Pointer",
            Type::Pointer(_) => "embedded field type cannot be a pointer",
            Type::Interface(_) if is_tparam => "embedded field type cannot be a (pointer to a) type parameter",
            Type::Interface(_) if is_ptr => "embedded field type cannot be a pointer to an interface",
            _ => return,
        };
        self.error(pos, msg);
    }

    fn declare_in_set(&mut self, set: &mut ObjSet, pos: Pos, obj: ObjId) -> bool {
        let alt = set.insert(self, obj);
        if alt.is_nil() {
            return true;
        }
        let mut err = ErrorDesc::new();
        err.addf(pos, format!("{} redeclared", self.obj(obj).name));
        self.add_alt_decl(&mut err, alt);
        self.report(err);
        false
    }
}
