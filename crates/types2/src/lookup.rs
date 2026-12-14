//! Port of types2/lookup.go: field and method lookup.

use crate::types::*;
use crate::typestring::{Qualifier, TypeWriter};
use dyigo_syntax::hash::HashSet;

/// An embedded type at the current depth.
struct EmbeddedType {
    typ: Ty,
    /// Field indices from depth 0.
    index: Vec<usize>,
    /// There was a pointer indirection on the path.
    indirect: bool,
    /// The type appears multiple times at this depth.
    multiples: bool,
}

/// The outcome of looking for a method.
#[derive(Clone, Copy, PartialEq)]
enum Found { Ok, NotFound, WrongName, Unexported, WrongSig, AmbigSel, PtrRecv, Field }

fn concat(list: &[usize], i: usize) -> Vec<usize> {
    [list, &[i]].concat()
}

impl Checker {
    /// Looks up a field or method. Returns (object, index path, indirect). The last
    /// index is that of the field, of the method in the declared methods of a
    /// named type, or of the method in the type set of an interface. `addressable`
    /// tells that `t` is the type of an addressable variable.
    ///
    /// If the object is NIL, a non-empty index path points to an ambiguous entry,
    /// and indirect says that a method was found but needs a pointer receiver.
    ///
    /// The signature of a method of a concrete type may not be set up yet; call
    /// `complete_method` (or `obj_decl`) before using it.
    pub fn lookup_field_or_method(&mut self, t: Ty, addressable: bool, pkg: PkgId, name: &str, fold_case: bool) -> (ObjId, Vec<usize>, bool) {
        // Defined pointer types have no methods, only the fields of their base
        // (go.dev/issue/8590).
        let n = self.as_named(t);
        if n.is_some() {
            let u = self.underlying(n);
            if matches!(self.ty(u), Type::Pointer(_)) {
                let r = self.lookup_field_or_method_impl(u, false, pkg, name, fold_case);
                if r.0.is_some() && self.is_func_obj(r.0) {
                    return (ObjId::NIL, vec![], false);
                }
                return r;
            }
        }
        self.lookup_field_or_method_impl(t, addressable, pkg, name, fold_case)
    }
    /// Like `lookup_field_or_method`, but does not find fields via defined pointer
    /// types. Only for that function and `missing_method`.
    pub fn lookup_field_or_method_impl(&mut self, t: Ty, addressable: bool, pkg: PkgId, name: &str, fold_case: bool) -> (ObjId, Vec<usize>, bool) {
        let not_found = (ObjId::NIL, vec![], false);
        if name == "_" {
            return not_found;
        }
        // Don't look at the underlying type before this: methods of the base of
        // a defined pointer type must not be found.
        let (typ, is_ptr) = self.deref(t);
        // Pointers to interfaces have no methods.
        if is_ptr && self.is_interface(typ) {
            return not_found;
        }

        let mut current = vec![EmbeddedType { typ, index: vec![], indirect: is_ptr, multiples: false }];
        // Named types seen at lower depths. Instances may be identical without
        // being equal.
        let mut seen: Vec<Ty> = vec![];

        while !current.is_empty() {
            let mut next: Vec<EmbeddedType> = vec![];
            let mut obj = ObjId::NIL;
            let mut index = vec![];
            let mut indirect = false;

            for e in &current {
                let named = self.as_named(e.typ);
                if named.is_some() {
                    // The type at the lower depth shadows this one.
                    if seen.iter().any(|s| self.identical(named, *s)) {
                        continue;
                    }
                    seen.push(named);
                    let (i, m) = self.named_lookup_method(named, pkg, name, fold_case);
                    if m.is_some() {
                        index = concat(&e.index, i as usize);
                        if obj.is_some() || e.multiples {
                            return (ObjId::NIL, index, false); // collision
                        }
                        obj = m;
                        indirect = e.indirect;
                        continue; // there can't be a matching field or interface method
                    }
                }

                let u = self.underlying(e.typ);
                match self.ty(u) {
                    Type::Struct { fields, .. } => {
                        for (i, f) in fields.clone().iter().enumerate() {
                            if self.same_id(*f, pkg, name, fold_case) {
                                index = concat(&e.index, i);
                                if obj.is_some() || e.multiples {
                                    return (ObjId::NIL, index, false); // collision
                                }
                                obj = *f;
                                indirect = e.indirect;
                                continue;
                            }
                            // Search embedded types next, unless there is a match
                            // (possibly a collision) at this depth.
                            if obj.is_nil() && self.is_embedded(*f) {
                                let (typ, is_ptr) = self.deref(self.obj_type(*f));
                                next.push(EmbeddedType {
                                    typ, index: concat(&e.index, i), indirect: e.indirect || is_ptr, multiples: e.multiples,
                                });
                            }
                        }
                    }
                    Type::Interface(_) => {
                        let s = self.iface_type_set(u);
                        let (i, m) = self.tset_lookup_method(&s, pkg, name, fold_case);
                        if m.is_some() {
                            index = concat(&e.index, i as usize);
                            if obj.is_some() || e.multiples {
                                return (ObjId::NIL, index, false); // collision
                            }
                            obj = m;
                            indirect = e.indirect;
                        }
                    }
                    _ => {}
                }
            }

            if obj.is_some() {
                // x.m() is also valid if x is addressable and &x has the method.
                if self.is_func_obj(obj) && self.has_ptr_recv(obj) && !indirect && !addressable {
                    return (ObjId::NIL, vec![], true);
                }
                return (obj, index, indirect);
            }
            current = self.consolidate_multiples(next);
        }
        not_found
    }
    /// Replaces entries of the same type by a single one marked as multiple.
    fn consolidate_multiples(&mut self, list: Vec<EmbeddedType>) -> Vec<EmbeddedType> {
        let mut out: Vec<EmbeddedType> = vec![];
        for e in list {
            match out.iter().position(|o| self.identical(o.typ, e.typ)) {
                Some(i) => out[i].multiples = true,
                None => out.push(e),
            }
        }
        out
    }

    /// Looks for a method of interface type `t` that `v` doesn't have. Returns it
    /// (or NIL) and whether it exists with a wrong type. If `v` is an interface and
    /// `static_` is not set, methods missing in `v` are accepted. `equivalent`
    /// compares signatures. If there is a missing method, `cause` is set.
    pub fn missing_method(
        &mut self, v: Ty, t: Ty, static_: bool, equivalent: &mut dyn FnMut(&mut Checker, Ty, Ty) -> bool, cause: &mut String,
    ) -> (ObjId, bool) {
        let tu = self.underlying(t);
        let methods = self.iface_type_set(tu);
        let mut state = Found::Ok;
        let mut m = ObjId::NIL;
        let mut f = ObjId::NIL; // the method of v, if found

        let vu = self.underlying(v);
        let vset = matches!(self.ty(vu), Type::Interface(_)).then(|| self.iface_type_set(vu));
        for want in &methods.methods {
            m = *want;
            let (pkg, name) = (self.obj(m).pkg, self.name(m));
            if let Some(vset) = &vset {
                f = self.tset_lookup_method(vset, pkg, &name, false).1;
                if f.is_nil() {
                    if !static_ {
                        continue;
                    }
                    state = Found::NotFound;
                    break;
                }
            } else {
                let (obj, index, indirect) = self.lookup_field_or_method_impl(v, false, pkg, &name, false);
                if obj.is_nil() {
                    f = ObjId::NIL;
                    state = if !index.is_empty() {
                        Found::AmbigSel
                    } else if indirect {
                        Found::PtrRecv
                    } else {
                        let (obj, ..) = self.lookup_field_or_method_impl(v, false, pkg, &name, true);
                        if obj.is_some() && self.is_func_obj(obj) {
                            f = obj;
                            // If the names are equal, the method must be unexported.
                            if self.name(f) == name { Found::Unexported } else { Found::WrongName }
                        } else {
                            Found::NotFound
                        }
                    };
                    break;
                }
                if !self.is_func_obj(obj) {
                    f = ObjId::NIL;
                    state = Found::Field;
                    break;
                }
                f = obj;
                self.complete_method(f);
            }
            let (ft, mt) = (self.obj_type(f), self.obj_type(m));
            if !equivalent(self, ft, mt) {
                state = Found::WrongSig;
                break;
            }
        }
        if state == Found::Ok {
            return (ObjId::NIL, false);
        }

        if f.is_some() {
            self.complete_method(f); // for func_string
        }
        let name = self.name(m);
        *cause = match state {
            Found::Ok => unreachable!(),
            Found::NotFound if self.is_interface_ptr(v) => format!("({})", self.interface_ptr_error(v)),
            Found::NotFound if self.is_interface_ptr(t) => format!("({})", self.interface_ptr_error(t)),
            Found::NotFound => format!("(missing method {name})"),
            Found::WrongName => {
                let (fs, ms) = (self.func_string(f, false), self.func_string(m, false));
                format!("(missing method {name})\n\t\thave {fs}\n\t\twant {ms}")
            }
            Found::Unexported => format!("(unexported method {name})"),
            Found::WrongSig => {
                let (mut fs, mut ms) = (self.func_string(f, false), self.func_string(m, false));
                if fs == ms {
                    // Disambiguate with package information (go.dev/issue/54258).
                    (fs, ms) = (self.func_string(f, true), self.func_string(m, true));
                }
                if fs == ms {
                    // Probably different type parameters of the same name
                    // (go.dev/issue/61685).
                    format!("(wrong type for method {name})")
                } else {
                    format!("(wrong type for method {name})\n\t\thave {fs}\n\t\twant {ms}")
                }
            }
            Found::AmbigSel => format!("(ambiguous selector {}.{name})", self.ts(v)),
            Found::PtrRecv => format!("(method {name} has pointer receiver)"),
            Found::Field => format!("({}.{name} is a field, not a method)", self.ts(v)),
        };
        (m, matches!(state, Found::WrongSig | Found::PtrRecv))
    }
    /// Does `v` have all methods of `t`? Also true if that is uncertain because
    /// `v` or an embedded field is invalid.
    pub fn has_all_methods(
        &mut self, v: Ty, t: Ty, static_: bool, equivalent: &mut dyn FnMut(&mut Checker, Ty, Ty) -> bool, cause: &mut String,
    ) -> bool {
        if !self.is_valid(v) {
            return true;
        }
        let (m, _) = self.missing_method(v, t, static_, equivalent, cause);
        m.is_nil() || self.has_invalid_embedded_fields(v, &mut HashSet::default())
    }
    fn has_invalid_embedded_fields(&mut self, t: Ty, seen: &mut HashSet<Ty>) -> bool {
        let s = self.deref_struct_ptr(t);
        let s = self.underlying(s);
        let Type::Struct { fields, .. } = self.ty(s) else { return false };
        let fields = fields.clone();
        seen.insert(s)
            && fields.iter().any(|f| {
                let t = self.obj_type(*f);
                self.is_embedded(*f) && (!self.is_valid(t) || self.has_invalid_embedded_fields(t, seen))
            })
    }

    pub fn is_interface_ptr(&mut self, t: Ty) -> bool {
        let u = self.underlying(t);
        let Type::Pointer(base) = *self.ty(u) else { return false };
        self.is_interface(base)
    }
    pub fn interface_ptr_error(&mut self, t: Ty) -> String {
        let u = self.underlying(t);
        let Type::Pointer(base) = *self.ty(u) else { panic!("not a pointer") };
        if self.is_type_param(base) {
            return format!("type {} is pointer to type parameter, not type parameter", self.ts(t));
        }
        format!("type {} is pointer to interface, not interface", self.ts(t))
    }
    /// Name and signature of `f`, without parameter names.
    pub fn func_string(&self, f: ObjId, pkg_info: bool) -> String {
        let mut w = TypeWriter::new(self, if pkg_info { Qualifier::Full } else { Qualifier::Check });
        w.buf.push_str(&self.obj(f).name);
        w.pkg_info = pkg_info;
        w.param_names = false;
        w.signature(self.sig(self.obj_type(f)));
        w.buf
    }

    /// Can a value of interface type `v` be asserted to have type `t`?
    pub fn assertable_to(&mut self, v: Ty, t: Ty, cause: &mut String) -> bool {
        // The dynamic type may implement any interface.
        self.is_interface(t) || self.has_all_methods(t, v, false, &mut |c, x, y| c.identical(x, y), cause)
    }
    /// Like `assertable_to`, also for interfaces only permitted as constraints.
    pub fn new_assertable_to(&mut self, v: Ty, t: Ty, cause: &mut String) -> bool {
        self.is_interface(t) || self.implements(t, v, false, cause)
    }

    /// The base of a pointer type and true, otherwise `typ` and false. Does not
    /// look under defined types.
    pub fn deref(&mut self, typ: Ty) -> (Ty, bool) {
        let t = self.unalias(typ);
        match *self.ty(t) {
            Type::Pointer(base) if base.is_nil() => (INVALID, true),
            Type::Pointer(base) => (base, true),
            _ => (typ, false),
        }
    }
    /// The base of a possibly defined pointer to struct type, otherwise `typ`.
    pub fn deref_struct_ptr(&mut self, typ: Ty) -> Ty {
        let u = self.underlying(typ);
        if let Type::Pointer(base) = *self.ty(u) {
            let b = self.underlying(base);
            if matches!(self.ty(b), Type::Struct { .. }) {
                return base;
            }
        }
        typ
    }
    /// Index and method, or (-1, NIL).
    pub fn method_index(&self, methods: &[ObjId], pkg: PkgId, name: &str, fold_case: bool) -> (isize, ObjId) {
        if name != "_" {
            if let Some(i) = methods.iter().position(|m| self.same_id(*m, pkg, name, fold_case)) {
                return (i as isize, methods[i]);
            }
        }
        (-1, ObjId::NIL)
    }
    /// The field names for an index path, such as "a.b.c".
    pub fn field_path(&mut self, mut typ: Ty, index: &[usize]) -> String {
        let mut names = vec![];
        for i in index {
            let s = self.deref_struct_ptr(typ);
            let s = self.underlying(s);
            let Type::Struct { fields, .. } = self.ty(s) else { break };
            let f = fields[*i];
            names.push(self.name(f));
            typ = self.obj_type(f);
        }
        names.join(".")
    }
}
