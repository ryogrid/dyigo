//! Access to the tables of the `Checker`, and constructors for types and objects.

use crate::types::*;
use dyigo_syntax::ast::ChanDir;
use dyigo_syntax::Pos;
use dyigo_syntax::hash::HashMap;
use std::rc::Rc;

impl Checker {
    pub fn new(conf: Config, source: Rc<std::cell::RefCell<dyigo_syntax::SourceMap>>) -> Checker {
        let mut c = Checker {
            conf, info: Info::default(), errors: vec![], source,
            types: vec![Type::Nil],
            objs: vec![Object { kind: ObjKind::Nil, parent: ScopeId::NIL, pos: 0, pkg: PkgId::NIL, name: "".into(), typ: Ty::NIL, order: 0, scope_pos: 0 }],
            scopes: vec![Scope::default()],
            pkgs: vec![Package::default()],
            pkg_map: HashMap::default(), import_map: HashMap::default(), import_errors: HashMap::default(),
            universe: ScopeId::NIL, unsafe_pkg: PkgId::NIL, any_type: Ty::NIL, error_type: Ty::NIL, comparable_type: Ty::NIL,
            empty_interface: Ty::NIL, pkg: PkgId::NIL, next_id: 1, obj_map: HashMap::default(), obj_list: vec![], files: vec![],
            versions: HashMap::default(), imports: vec![], dot_import_map: HashMap::default(), broken_aliases: Default::default(),
            union_type_sets: HashMap::default(), used_vars: Default::default(), used_pkg_names: Default::default(),
            mono: Default::default(), had_error: false, methods: HashMap::default(), untyped: HashMap::default(), delayed: vec![],
            obj_path: vec![], obj_path_idx: HashMap::default(), cleaners: vec![], env: Env::default(), init_order: vec![],
            ctxt: Default::default(),
        };
        c.define_universe();
        c
    }

    // ---- types

    pub fn new_type(&mut self, t: Type) -> Ty {
        self.types.push(t);
        Ty(self.types.len() as u32 - 1)
    }
    /// The type as declared; does not look through aliases.
    pub fn ty(&self, t: Ty) -> &Type {
        &self.types[t.0 as usize]
    }
    pub fn ty_mut(&mut self, t: Ty) -> &mut Type {
        &mut self.types[t.0 as usize]
    }
    pub fn new_pointer(&mut self, t: Ty) -> Ty {
        self.new_type(Type::Pointer(t))
    }
    pub fn new_slice(&mut self, t: Ty) -> Ty {
        self.new_type(Type::Slice(t))
    }
    pub fn new_array(&mut self, elem: Ty, len: i64) -> Ty {
        self.new_type(Type::Array { len, elem })
    }
    pub fn new_map(&mut self, key: Ty, elem: Ty) -> Ty {
        self.new_type(Type::Map { key, elem })
    }
    pub fn new_chan(&mut self, dir: ChanDir, elem: Ty) -> Ty {
        self.new_type(Type::Chan { dir, elem })
    }
    /// NIL for an empty list, as NewTuple.
    pub fn new_tuple(&mut self, vars: &[ObjId]) -> Ty {
        if vars.is_empty() { Ty::NIL } else { self.new_type(Type::Tuple(vars.into())) }
    }
    pub fn new_signature(&mut self, s: Signature) -> Ty {
        self.new_type(Type::Signature(s))
    }

    /// The signature `t`; panics if it is not one. Call `underlying` first for
    /// types that may be named.
    pub fn sig(&self, t: Ty) -> &Signature {
        match self.ty(t) {
            Type::Signature(s) => s,
            x => panic!("not a signature: {x:?}"),
        }
    }
    pub fn sig_mut(&mut self, t: Ty) -> &mut Signature {
        match self.ty_mut(t) {
            Type::Signature(s) => s,
            x => panic!("not a signature: {x:?}"),
        }
    }
    pub fn named(&self, t: Ty) -> &Named {
        match self.ty(t) {
            Type::Named(n) => n,
            x => panic!("not a named type: {x:?}"),
        }
    }
    pub fn named_mut(&mut self, t: Ty) -> &mut Named {
        match self.ty_mut(t) {
            Type::Named(n) => n,
            x => panic!("not a named type: {x:?}"),
        }
    }
    pub fn iface(&self, t: Ty) -> &Interface {
        match self.ty(t) {
            Type::Interface(n) => n,
            x => panic!("not an interface: {x:?}"),
        }
    }
    pub fn iface_mut(&mut self, t: Ty) -> &mut Interface {
        match self.ty_mut(t) {
            Type::Interface(n) => n,
            x => panic!("not an interface: {x:?}"),
        }
    }
    pub fn tparam(&self, t: Ty) -> &TypeParam {
        match self.ty(t) {
            Type::TypeParam(n) => n,
            x => panic!("not a type parameter: {x:?}"),
        }
    }
    pub fn tparam_mut(&mut self, t: Ty) -> &mut TypeParam {
        match self.ty_mut(t) {
            Type::TypeParam(n) => n,
            x => panic!("not a type parameter: {x:?}"),
        }
    }
    pub fn alias(&self, t: Ty) -> &Alias {
        match self.ty(t) {
            Type::Alias(n) => n,
            x => panic!("not an alias: {x:?}"),
        }
    }
    pub fn alias_mut(&mut self, t: Ty) -> &mut Alias {
        match self.ty_mut(t) {
            Type::Alias(n) => n,
            x => panic!("not an alias: {x:?}"),
        }
    }
    /// The variables of a tuple; empty for NIL.
    pub fn tuple(&self, t: Ty) -> ObjList {
        match self.ty(t) {
            Type::Tuple(v) => v.clone(),
            Type::Nil => no_objs(),
            x => panic!("not a tuple: {x:?}"),
        }
    }

    // ---- objects

    pub fn obj(&self, o: ObjId) -> &Object {
        &self.objs[o.0 as usize]
    }
    pub fn obj_mut(&mut self, o: ObjId) -> &mut Object {
        assert!(o.is_some());
        &mut self.objs[o.0 as usize]
    }
    pub fn name(&self, o: ObjId) -> Rc<str> {
        self.obj(o).name.clone()
    }
    /// `obj.Type()`; NIL while the object is not set up.
    pub fn obj_type(&self, o: ObjId) -> Ty {
        self.obj(o).typ
    }
    pub fn new_obj(&mut self, kind: ObjKind, pos: Pos, pkg: PkgId, name: &str, typ: Ty) -> ObjId {
        self.objs.push(Object { kind, parent: ScopeId::NIL, pos, pkg, name: name.into(), typ, order: 0, scope_pos: 0 });
        ObjId(self.objs.len() as u32 - 1)
    }
    pub fn new_type_name(&mut self, pos: Pos, pkg: PkgId, name: &str, typ: Ty) -> ObjId {
        self.new_obj(ObjKind::TypeName, pos, pkg, name, typ)
    }
    pub fn new_var(&mut self, kind: VarKind, pos: Pos, pkg: PkgId, name: &str, typ: Ty) -> ObjId {
        self.new_obj(ObjKind::Var { kind, embedded: false, origin: ObjId::NIL }, pos, pkg, name, typ)
    }
    pub fn new_param(&mut self, pos: Pos, pkg: PkgId, name: &str, typ: Ty) -> ObjId {
        self.new_var(VarKind::ParamVar, pos, pkg, name, typ)
    }
    pub fn new_field(&mut self, pos: Pos, pkg: PkgId, name: &str, typ: Ty, embedded: bool) -> ObjId {
        self.new_obj(ObjKind::Var { kind: VarKind::FieldVar, embedded, origin: ObjId::NIL }, pos, pkg, name, typ)
    }
    /// `sig` may be NIL.
    pub fn new_func(&mut self, pos: Pos, pkg: PkgId, name: &str, sig: Ty) -> ObjId {
        self.new_obj(ObjKind::Func { origin: ObjId::NIL, has_ptr_recv: false }, pos, pkg, name, sig)
    }
    pub fn is_type_name(&self, o: ObjId) -> bool {
        o.is_some() && matches!(self.obj(o).kind, ObjKind::TypeName)
    }
    pub fn is_func_obj(&self, o: ObjId) -> bool {
        matches!(self.obj(o).kind, ObjKind::Func { .. })
    }
    pub fn is_var(&self, o: ObjId) -> bool {
        matches!(self.obj(o).kind, ObjKind::Var { .. })
    }
    pub fn is_field(&self, o: ObjId) -> bool {
        matches!(self.obj(o).kind, ObjKind::Var { kind: VarKind::FieldVar, .. })
    }
    pub fn is_embedded(&self, o: ObjId) -> bool {
        matches!(self.obj(o).kind, ObjKind::Var { embedded: true, .. })
    }
    /// The object from which an instantiated field or method was derived, or itself.
    pub fn origin(&self, o: ObjId) -> ObjId {
        match self.obj(o).kind {
            ObjKind::Var { origin, .. } | ObjKind::Func { origin, .. } if origin.is_some() => origin,
            _ => o,
        }
    }

    // ---- packages

    pub fn package(&self, p: PkgId) -> &Package {
        &self.pkgs[p.0 as usize]
    }
    pub fn new_package(&mut self, path: &str, name: &str) -> PkgId {
        let scope = self.new_scope(self.universe, 0, 0);
        self.pkgs.push(Package { path: path.into(), name: name.into(), scope, ..Package::default() });
        PkgId(self.pkgs.len() as u32 - 1)
    }
    /// Same package, or both NIL, or the same import path.
    pub fn same_pkg(&self, a: PkgId, b: PkgId) -> bool {
        a == b || (a.is_some() && b.is_some() && self.package(a).path == self.package(b).path)
    }

    /// Runs `f` at the end of the current package-level declaration (`later`).
    pub fn later(&mut self, f: impl FnOnce(&mut Checker) + 'static) {
        self.delayed.push((self.env.version, Box::new(f)));
    }
    pub fn needs_cleanup(&mut self, t: Ty) {
        self.cleaners.push(t);
    }
}

pub fn is_exported(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}
