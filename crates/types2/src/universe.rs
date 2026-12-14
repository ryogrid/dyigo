//! Port of types2/universe.go and basic.go.

use crate::constant::Const;
use crate::store::is_exported;
use crate::types::*;
use std::rc::Rc;

pub struct PredeclaredFunc {
    pub id: BuiltinId,
    pub name: &'static str,
    pub nargs: usize,
    pub variadic: bool,
    pub kind: ExprClass,
}

const fn f(id: BuiltinId, name: &'static str, nargs: usize, variadic: bool, stmt: bool) -> PredeclaredFunc {
    let kind = if stmt { ExprClass::Statement } else { ExprClass::Expression };
    PredeclaredFunc { id, name, nargs, variadic, kind }
}
/// Indexed by `BuiltinId`.
pub const PREDECLARED_FUNCS: [PredeclaredFunc; 28] = {
    use BuiltinId::*;
    [
        f(Append, "append", 1, true, false),
        f(Cap, "cap", 1, false, false),
        f(Clear, "clear", 1, false, true),
        f(Close, "close", 1, false, true),
        f(Complex, "complex", 2, false, false),
        f(Copy, "copy", 2, false, true),
        f(Delete, "delete", 2, false, true),
        f(Imag, "imag", 1, false, false),
        f(Len, "len", 1, false, false),
        f(Make, "make", 1, true, false),
        f(Max, "max", 1, true, false),
        f(Min, "min", 1, true, false),
        f(New, "new", 1, false, false),
        f(Panic, "panic", 1, false, true),
        f(Print, "print", 0, true, true),
        f(Println, "println", 0, true, true),
        f(Real, "real", 1, false, false),
        f(Recover, "recover", 0, false, true),
        f(Add, "Add", 2, false, false),
        f(Alignof, "Alignof", 1, false, false),
        f(Offsetof, "Offsetof", 1, false, false),
        f(Sizeof, "Sizeof", 1, false, false),
        f(Slice, "Slice", 2, false, false),
        f(SliceData, "SliceData", 1, false, false),
        f(String, "String", 2, false, false),
        f(StringData, "StringData", 1, false, false),
        f(Assert, "assert", 1, false, true),
        f(Trace, "trace", 0, true, false),
    ]
};

impl Checker {
    pub fn define_universe(&mut self) {
        self.universe = self.new_scope(ScopeId::NIL, 0, 0);
        self.unsafe_pkg = self.new_package("unsafe", "unsafe");
        self.pkgs[self.unsafe_pkg.0 as usize].complete = true;
        self.pkg_map.insert("unsafe".into(), self.unsafe_pkg);

        for (i, (kind, _, name)) in BASICS.iter().enumerate() {
            assert_eq!(*kind as usize, i);
            let t = self.new_type(Type::Basic(*kind, name));
            assert_eq!(t, kind.ty());
            self.define(ObjKind::TypeName, name, t);
        }
        for (want, kind, name) in [(BYTE, BasicKind::Uint8, "byte"), (RUNE, BasicKind::Int32, "rune")] {
            assert_eq!(self.new_type(Type::Basic(kind, name)), want);
            self.define(ObjKind::TypeName, name, want);
        }

        // type error interface{ Error() string }
        let obj = self.new_type_name(0, PkgId::NIL, "error", Ty::NIL);
        let named = self.predeclared_named(obj);
        let recv = self.new_var(VarKind::RecvVar, 0, PkgId::NIL, "", named);
        let res = self.new_var(VarKind::ResultVar, 0, PkgId::NIL, "", BasicKind::String.ty());
        let sig = self.new_signature(Signature { recv, results: Rc::new([res]), ..Signature::default() });
        let err = self.new_func(0, PkgId::NIL, "Error", sig);
        let all = vec![Term { tilde: false, typ: Ty::NIL }];
        let tset = TypeSet { methods: vec![err], terms: all.clone(), comparable: false };
        let ityp = self.new_type(Type::Interface(Interface {
            methods: vec![err], complete: true, tset: Some(Rc::new(tset)), ..Interface::default()
        }));
        self.finish_predeclared(named, ityp);
        self.insert_universe(obj);
        self.error_type = named;

        // type any = interface{}
        let tset = TypeSet { methods: vec![], terms: all.clone(), comparable: false };
        self.empty_interface =
            self.new_type(Type::Interface(Interface { complete: true, tset: Some(Rc::new(tset)), ..Interface::default() }));
        let obj = self.new_type_name(0, PkgId::NIL, "any", Ty::NIL);
        self.any_type = self.new_type(Type::Alias(Alias {
            obj, orig: Ty::NIL, tparams: no_types(), targs: no_types(), from_rhs: self.empty_interface, actual: self.empty_interface,
        }));
        self.alias_mut(self.any_type).orig = self.any_type;
        self.obj_mut(obj).typ = self.any_type;
        self.insert_universe(obj);

        // type comparable interface{ /* all comparable types */ }
        let obj = self.new_type_name(0, PkgId::NIL, "comparable", Ty::NIL);
        let named = self.predeclared_named(obj);
        let tset = TypeSet { methods: vec![], terms: all, comparable: true };
        let ityp = self.new_type(Type::Interface(Interface { complete: true, tset: Some(Rc::new(tset)), ..Interface::default() }));
        self.finish_predeclared(named, ityp);
        self.insert_universe(obj);
        self.comparable_type = named;

        let bool_type = BasicKind::UntypedBool.ty();
        self.define(ObjKind::Const { val: Some(Const::Bool(true)) }, "true", bool_type);
        self.define(ObjKind::Const { val: Some(Const::Bool(false)) }, "false", bool_type);
        self.define(ObjKind::Const { val: Some(Const::int(0)) }, "iota", BasicKind::UntypedInt.ty());
        self.define(ObjKind::Nil, "nil", BasicKind::UntypedNil.ty());
        for (i, p) in PREDECLARED_FUNCS.iter().enumerate() {
            assert_eq!(p.id as usize, i);
            if self.conf.test_funcs || !matches!(p.id, BuiltinId::Assert | BuiltinId::Trace) {
                self.define(ObjKind::Builtin(p.id), p.name, INVALID);
            }
        }
    }

    fn predeclared_named(&mut self, obj: ObjId) -> Ty {
        let t = self.new_type(Type::Named(Named {
            obj, inst: None, unpacked: true, has_methods: true, has_under: false, has_var_size: false, var_size: false,
            allow_nil_rhs: false, from_rhs: Ty::NIL, tparams: no_types(), underlying: Ty::NIL, methods: vec![],
        }));
        self.obj_mut(obj).typ = t;
        t
    }
    fn finish_predeclared(&mut self, named: Ty, under: Ty) {
        let n = self.named_mut(named);
        n.from_rhs = under;
        n.underlying = under;
        n.has_under = true;
    }

    fn define(&mut self, kind: ObjKind, name: &str, typ: Ty) {
        let o = self.new_obj(kind, 0, PkgId::NIL, name, typ);
        self.insert_universe(o);
    }
    /// Objects with exported names go to package unsafe.
    fn insert_universe(&mut self, o: ObjId) {
        let name = self.name(o);
        if name.contains(' ') {
            return; // untyped and invalid types
        }
        let mut scope = self.universe;
        if is_exported(&name) {
            scope = self.package(self.unsafe_pkg).scope;
            self.obj_mut(o).pkg = self.unsafe_pkg;
        }
        assert!(self.scope_insert(scope, o).is_nil());
    }
}
