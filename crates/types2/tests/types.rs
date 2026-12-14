//! Tests of type identity, type sets, instantiation, inference, lookup and
//! sizes with types made by hand.

use dyigo_syntax::ast::ChanDir;
use dyigo_types2::errors::ErrorDesc;
use dyigo_types2::subst::make_subst_map;
use dyigo_types2::unify::{Unifier, ASSIGN, EXACT, INEXACT};
use dyigo_types2::*;

const INT: Ty = BasicKind::Int.ty();
const STRING: Ty = BasicKind::String.ty();
const BOOL: Ty = BasicKind::Bool.ty();

/// A checker with a package and some source, so that positions below 1000 exist.
fn checker() -> Checker {
    let mut c = Checker::new(Config::default(), Default::default());
    c.source.borrow_mut().add("a.go", &[b' '; 1000]);
    c.pkg = c.new_package("p", "p");
    c
}
fn named(c: &mut Checker, name: &str, rhs: Ty) -> Ty {
    let o = c.new_type_name(1, c.pkg, name, Ty::NIL);
    c.new_named(o, rhs, &[])
}
fn tparam(c: &mut Checker, name: &str, bound: Ty) -> Ty {
    let o = c.new_type_name(1, c.pkg, name, Ty::NIL);
    c.new_type_param(o, bound)
}
fn fields(c: &mut Checker, list: &[(&str, Ty, bool)]) -> Ty {
    let fields = list.iter().map(|(n, t, e)| c.new_field(1, c.pkg, n, *t, *e)).collect();
    c.new_type(Type::Struct { fields, tags: [].into() })
}
fn func(c: &mut Checker, params: &[Ty], results: &[Ty]) -> Ty {
    let params = params.iter().map(|t| c.new_param(1, c.pkg, "x", *t)).collect();
    let results = results.iter().map(|t| c.new_param(1, c.pkg, "", *t)).collect();
    c.new_signature(Signature { params, results, ..Signature::default() })
}
fn iface(c: &mut Checker, methods: &[(&str, Ty)], embeddeds: &[Ty]) -> Ty {
    let methods: Vec<_> = methods.iter().map(|(n, t)| c.new_func(1, c.pkg, n, *t)).collect();
    c.new_interface_type(&methods, embeddeds)
}
/// `interface{ ~a | b }` for [(true, a), (false, b)]
fn union(c: &mut Checker, terms: &[(bool, Ty)]) -> Ty {
    let u = c.new_union(terms.iter().map(|(tilde, typ)| Term { tilde: *tilde, typ: *typ }).collect());
    iface(c, &[], &[u])
}
fn method(c: &mut Checker, t: Ty, recv: Ty, name: &str, rparams: &[Ty], sig: Ty) -> ObjId {
    let r = c.new_var(VarKind::RecvVar, 1, c.pkg, "r", recv);
    c.sig_mut(sig).recv = r;
    c.sig_mut(sig).rparams = rparams.into();
    let m = c.new_func(1, c.pkg, name, sig);
    c.named_add_method(t, m);
    m
}
fn inst(c: &mut Checker, orig: Ty, targs: &[Ty]) -> Ty {
    c.instance(1, orig, targs, Ty::NIL)
}
fn implements(c: &mut Checker, v: Ty, t: Ty) -> Result<(), String> {
    let mut cause = String::new();
    if c.implements(v, t, true, &mut cause) { Ok(()) } else { Err(cause) }
}

#[test]
fn identity() {
    let c = &mut checker();
    assert!(c.identical(BYTE, BasicKind::Uint8.ty()));
    assert!(!c.identical(INT, BasicKind::Int64.ty()));
    let (a, b) = (c.new_slice(INT), c.new_slice(INT));
    assert!(a != b && c.identical(a, b));
    let (a, b) = (c.new_chan(ChanDir::Both, INT), c.new_chan(ChanDir::Send, INT));
    assert!(!c.identical(a, b));
    let (a, b) = (named(c, "A", INT), named(c, "A", INT));
    assert!(c.identical(a, a) && !c.identical(a, b) && !c.identical(a, INT));
    let o = c.new_type_name(1, c.pkg, "Alias", Ty::NIL);
    let al = c.new_alias(o, a);
    assert!(c.identical(al, a));

    let (a, b, d) = (fields(c, &[("x", INT, false)]), fields(c, &[("x", INT, false)]), fields(c, &[("y", INT, false)]));
    assert!(c.identical(a, b) && !c.identical(a, d));
    let Type::Struct { fields: f, .. } = c.ty(a).clone() else { panic!() };
    let tagged = c.new_type(Type::Struct { fields: f, tags: ["t".to_string()].into() });
    assert!(!c.identical(a, tagged) && c.identical_ignore_tags(a, tagged));

    let s = c.new_slice(INT);
    let (a, b) = (func(c, &[s], &[INT]), func(c, &[s], &[INT]));
    assert!(c.identical(a, b));
    c.sig_mut(b).variadic = true;
    assert!(!c.identical(a, b));
}

#[test]
fn identity_of_interfaces() {
    let c = &mut checker();
    let f = func(c, &[], &[]);
    let a = iface(c, &[("A", f), ("b", f)], &[]);
    let b = iface(c, &[("b", f), ("A", f)], &[]);
    assert!(c.identical(a, b));
    assert!(!c.identical(a, c.empty_interface));
    let (x, y) = (union(c, &[(true, INT), (false, STRING)]), union(c, &[(false, STRING), (true, INT), (false, INT)]));
    assert!(c.identical(x, y));

    // interface{ m() <itself> } is compared without endless recursion.
    let list = list_type(c);
    let cyclic = |c: &mut Checker| {
        let t = c.new_interface();
        let sig = func(c, &[], &[t]);
        let m = c.new_func(1, c.pkg, "m", sig);
        c.iface_mut(t).methods = vec![m];
        c.iface_mut(t).complete = true;
        t
    };
    let (x, y) = (cyclic(c), cyclic(c));
    assert!(c.identical(x, y));
    assert_eq!(inst(c, list, &[x]), inst(c, list, &[y]));
}

#[test]
fn identity_of_generic_signatures() {
    let c = &mut checker();
    let generic = |c: &mut Checker, name: &str, elem: bool| {
        let p = tparam(c, name, Ty::NIL);
        let s = c.new_slice(p);
        let bound = union(c, &[(true, if elem { s } else { INT })]);
        c.tparam_mut(p).bound = bound;
        let f = func(c, &[p], &[s]);
        c.sig_mut(f).tparams = c.bind_tparams(&[p]);
        f
    };
    let (x, y, z) = (generic(c, "P", true), generic(c, "Q", true), generic(c, "P", false));
    assert!(c.identical(x, y) && !c.identical(x, z));
}

#[test]
fn term_lists() {
    let c = &mut checker();
    let my = named(c, "My", INT);
    let t = |tilde, typ| Term { tilde, typ };
    assert_eq!(c.terms_norm(&[t(false, INT), t(false, STRING), t(true, INT), t(false, my)]), [t(true, INT), t(false, STRING)]);
    assert_eq!(c.terms_norm(&[t(false, INT), Term::ALL, t(false, STRING)]), [Term::ALL]);
    assert_eq!(c.terms_norm(&[]), []);
    assert_eq!(c.terms_intersect(&[t(true, INT), t(false, STRING)], &[t(false, my), t(true, BOOL)]), [t(false, my)]);
    assert_eq!(c.terms_intersect(&[Term::ALL], &[t(false, INT)]), [t(false, INT)]);
    assert!(c.terms_subset_of(&[t(false, my), t(false, INT)], &[t(true, INT)]));
    assert!(!c.terms_subset_of(&[t(true, INT)], &[t(false, INT), t(false, my)]));
    assert!(c.terms_subset_of(&[], &[]) && !c.terms_subset_of(&[Term::ALL], &[]));
    assert!(c.terms_include(&[t(true, INT)], my) && !c.terms_include(&[t(false, INT)], my));
    assert_eq!(c.terms_string(&[t(true, INT), t(false, my)]), "~int | p.My");
    assert_eq!(c.terms_string(&[]), "∅");
}

#[test]
fn type_sets() {
    let c = &mut checker();
    let f = func(c, &[], &[]);
    let (a, b) = (iface(c, &[("m", f)], &[]), iface(c, &[("A", f)], &[]));
    let ab = iface(c, &[], &[a, b]);
    let s = c.iface_type_set(ab);
    assert_eq!(s.methods.iter().map(|m| c.name(*m).to_string()).collect::<Vec<_>>(), ["A", "m"]);
    assert!(c.tset_is_method_set(&s));

    // comparable keeps the comparable terms only.
    let sl = c.new_slice(INT);
    let u = union(c, &[(false, INT), (false, sl)]);
    let cmp = iface(c, &[], &[u, c.comparable_type]);
    let s = c.iface_type_set(cmp);
    assert_eq!(s.terms, [Term { tilde: false, typ: INT }]);
    assert!(!s.comparable && c.iface_is_comparable(cmp) && !c.iface_is_comparable(u));
    let none = iface(c, &[], &[INT, STRING]);
    assert!(c.iface_type_set(none).terms.is_empty());

    // Duplicate methods are errors only if their types differ.
    let g = func(c, &[INT], &[]);
    let (m1, m2) = (iface(c, &[("m", f)], &[]), iface(c, &[("m", g)], &[]));
    for (other, errors) in [(m1, 0), (m2, 1)] {
        let dup = iface(c, &[], &[a, other]);
        c.iface_type_set(dup);
        for (_, action) in std::mem::take(&mut c.delayed) {
            action(c);
        }
        assert_eq!(c.errors.len(), errors);
    }
    assert!(c.errors[0].msg.starts_with("duplicate method m\n\t"), "{}", c.errors[0].msg);
}

#[test]
fn comparability_and_core_types() {
    let c = &mut checker();
    let sl = c.new_slice(INT);
    let st = fields(c, &[("a", INT, false), ("b", sl, false)]);
    assert_eq!(c.comparable_type(st, true).unwrap(), "struct containing []int cannot be compared");
    let arr = c.new_array(st, 2);
    assert_eq!(c.comparable_type(arr, true).unwrap(), "[2]struct{a int; b []int} cannot be compared");
    assert!(c.comparable(c.any_type) && c.comparable_type(c.any_type, false).is_some());

    let (both, send, recv) = (c.new_chan(ChanDir::Both, INT), c.new_chan(ChanDir::Send, INT), c.new_chan(ChanDir::Recv, INT));
    let core = |c: &mut Checker, terms: &[(bool, Ty)]| {
        let u = union(c, terms);
        let p = tparam(c, "P", u);
        c.common_under(p, &mut |_, _, _| None)
    };
    assert_eq!(core(c, &[(false, both), (false, send)]), Ok(send));
    assert_eq!(core(c, &[(false, send), (false, recv)]).unwrap_err(), "channels chan<- int and <-chan int have conflicting directions");
    assert_eq!(core(c, &[(false, INT), (false, STRING)]).unwrap_err(), "int and string have different underlying types");
    let p = tparam(c, "P", c.any_type);
    assert_eq!(c.common_under(p, &mut |_, _, _| None).unwrap_err(), "no specific type");
    let u = union(c, &[(true, INT), (false, STRING)]);
    let p = tparam(c, "P", u);
    assert!(c.all_ordered(p) && !c.all_integer(p) && !c.is_integer(p));
}

/// type List[T any] struct { next *List[T]; val T }
fn list_type(c: &mut Checker) -> Ty {
    let list = named(c, "List", Ty::NIL);
    let t = tparam(c, "T", c.any_type);
    c.named_set_type_params(list, &[t]);
    let self_inst = inst(c, list, &[t]);
    let ptr = c.new_pointer(self_inst);
    c.named_mut(list).from_rhs = fields(c, &[("next", ptr, false), ("val", t, false)]);
    list
}

#[test]
fn instances_are_shared() {
    let c = &mut checker();
    let list = list_type(c);
    let a = inst(c, list, &[INT]);
    assert_eq!(a, inst(c, list, &[INT]));
    assert_ne!(a, inst(c, list, &[STRING]));
    // Identical but distinct type arguments.
    let (s1, s2) = (c.new_slice(INT), c.new_slice(INT));
    assert_eq!(inst(c, list, &[s1]), inst(c, list, &[s2]));
    let f = func(c, &[], &[]);
    let (i1, i2) = (iface(c, &[("m", f)], &[]), iface(c, &[("m", f)], &[]));
    assert_eq!(inst(c, list, &[i1]), inst(c, list, &[i2]));

    let u = c.underlying(a);
    assert_eq!(c.ts(u), "struct{next *List[int]; val int}");
    let Type::Struct { fields, .. } = c.ty(u) else { panic!() };
    let next = c.obj_type(fields[0]);
    assert_eq!(c.deref(next), (a, true));
}

#[test]
fn expanding_types_terminate() {
    let c = &mut checker();
    // type T[P any] struct { f *T[*P] }
    let t = named(c, "T", Ty::NIL);
    let p = tparam(c, "P", c.any_type);
    c.named_set_type_params(t, &[p]);
    let pp = c.new_pointer(p);
    let inner = inst(c, t, &[pp]);
    let f = c.new_pointer(inner);
    c.named_mut(t).from_rhs = fields(c, &[("f", f, false)]);
    let a = inst(c, t, &[INT]);
    let u = c.underlying(a);
    assert_eq!(c.ts(u), "struct{f *T[*int]}");
}

#[test]
fn substitution() {
    let c = &mut checker();
    let p = tparam(c, "P", c.any_type);
    let m = c.new_map(STRING, p);
    let f = func(c, &[m, INT], &[p]);
    let smap = make_subst_map(&[p], &[BOOL]);
    let g = c.subst(0, f, &smap, Ty::NIL);
    assert_eq!(c.ts(g), "func(x map[string]bool, x int) bool");
    // Unchanged parts are shared, and nothing is copied without need.
    assert_eq!(c.sig(f).params[1], c.sig(g).params[1]);
    assert_eq!(c.origin(c.sig(g).params[0]), c.sig(f).params[0]);
    assert_eq!(c.subst(0, g, &smap, Ty::NIL), g);
    assert_eq!(c.subst(0, f, &make_subst_map(&[p], &[Ty::NIL]), Ty::NIL), f);

    // A generic function loses its type parameters.
    c.sig_mut(f).tparams = c.bind_tparams(&[p]);
    let g = inst(c, f, &[BOOL]);
    assert!(c.sig(g).tparams.is_empty());
    assert_eq!(g, inst(c, f, &[BOOL]));
}

#[test]
fn generic_alias() {
    let c = &mut checker();
    let o = c.new_type_name(1, c.pkg, "A", Ty::NIL);
    let p = tparam(c, "P", c.any_type);
    let rhs = c.new_slice(p);
    let a = c.new_alias(o, rhs);
    c.alias_mut(a).tparams = c.bind_tparams(&[p]);
    assert!(c.is_generic(a));
    let ai = inst(c, a, &[INT]);
    let s = c.new_slice(INT);
    assert!(c.identical(ai, s) && !c.is_generic(ai));
    assert_eq!(inst(c, a, &[INT, INT]), INVALID);
    assert_eq!(c.errors[0].msg, "too many type arguments for type A: have 2, want 1");
}

#[test]
fn instantiated_methods() {
    let c = &mut checker();
    let list = list_type(c);
    // func (r *List[R]) Get() R
    let r = tparam(c, "R", c.any_type);
    let recv = inst(c, list, &[r]);
    let recv = c.new_pointer(recv);
    let sig = func(c, &[], &[r]);
    let get = method(c, list, recv, "Get", &[r], sig);
    // func (r List[R]) Map[U interface{ ~*R }](U) R, a method of Go 1.27
    let u = tparam(c, "U", Ty::NIL);
    let ptr = c.new_pointer(r);
    c.tparam_mut(u).bound = union(c, &[(true, ptr)]);
    let sig = func(c, &[u], &[r]);
    c.sig_mut(sig).tparams = c.bind_tparams(&[u]);
    let recv = inst(c, list, &[r]);
    method(c, list, recv, "Map", &[r], sig);

    let li = inst(c, list, &[INT]);
    let (m, index, _) = c.lookup_field_or_method(li, true, c.pkg, "Get", false);
    assert_eq!((c.origin(m), index), (get, vec![0]));
    assert_eq!(c.func_string(m, false), "Get() int");
    assert_eq!(c.ts(c.obj_type(c.sig(c.obj_type(m)).recv)), "*List[int]");
    // Get needs a pointer.
    assert_eq!(c.lookup_field_or_method(li, false, c.pkg, "Get", false), (ObjId::NIL, vec![], true));

    let (m, ..) = c.lookup_field_or_method(li, false, c.pkg, "Map", false);
    let sig = c.obj_type(m);
    let fresh = c.sig(sig).tparams[0];
    assert!(fresh != u && c.sig(sig).rparams.is_empty());
    assert_eq!(c.obj_type(c.sig(sig).params[0]), fresh);
    assert_eq!(c.ts(c.tparam(fresh).bound), "interface{~*int}");
}

#[test]
fn interface_instances_have_named_receivers() {
    let c = &mut checker();
    // type I[P any] interface { m() }
    let i = named(c, "I", Ty::NIL);
    let p = tparam(c, "P", c.any_type);
    c.named_set_type_params(i, &[p]);
    let sig = func(c, &[], &[]);
    c.sig_mut(sig).recv = c.new_var(VarKind::RecvVar, 1, c.pkg, "", i);
    c.named_mut(i).from_rhs = iface(c, &[("m", sig)], &[]);
    let ii = inst(c, i, &[INT]);
    let (m, ..) = c.lookup_field_or_method(ii, false, c.pkg, "m", false);
    assert_eq!(c.obj_type(c.sig(c.obj_type(m)).recv), ii);
}

#[test]
fn satisfaction() {
    let c = &mut checker();
    let my = named(c, "My", INT);
    let (exact, tilde) = (union(c, &[(false, INT), (false, STRING)]), union(c, &[(true, INT)]));
    assert_eq!(implements(c, my, tilde), Ok(()));
    let e = named(c, "E", exact);
    assert_eq!(implements(c, my, e).unwrap_err(), "My does not satisfy E (possibly missing ~ for int in E)");
    assert_eq!(implements(c, BOOL, e).unwrap_err(), "bool does not satisfy E (bool missing in int | string)");
    let sl = c.new_slice(INT);
    assert_eq!(implements(c, sl, c.comparable_type).unwrap_err(), "[]int does not satisfy comparable");
    assert_eq!(implements(c, c.any_type, c.comparable_type), Ok(()));
    c.env.version = GoVersion(1, 19);
    assert_eq!(implements(c, c.any_type, c.comparable_type).unwrap_err(), "any to satisfy comparable requires go1.20 or later");
    assert_eq!(implements(c, INT, c.error_type).unwrap_err(), "int does not satisfy error (missing method Error)");

    let f = func(c, &[INT], &[]);
    method(c, my, my, "Error", &[], f);
    assert_eq!(
        implements(c, my, c.error_type).unwrap_err(),
        "My does not satisfy error (wrong type for method Error)\n\t\thave Error(int)\n\t\twant Error() string"
    );
    let p = tparam(c, "P", tilde);
    assert_eq!(c.verify(1, &[p], &[my]), (-1, Ok(())));
    assert_eq!(c.verify(1, &[p], &[STRING]).0, 0);
}

#[test]
fn lookup() {
    let c = &mut checker();
    let f = func(c, &[], &[]);
    let inner = fields(c, &[("x", INT, false)]);
    let a = named(c, "A", inner);
    let b = named(c, "B", inner);
    method(c, a, a, "M", &[], f);
    let pb = c.new_pointer(b);
    let outer = fields(c, &[("y", INT, false), ("A", a, true)]);
    let (o, index, indirect) = c.lookup_field_or_method(outer, false, c.pkg, "x", false);
    assert!(c.is_field(o) && index == [1, 0] && !indirect);
    assert_eq!(c.field_path(outer, &index), "A.x");
    let (m, ..) = c.lookup_field_or_method(outer, false, c.pkg, "M", false);
    assert!(m.is_some() && c.is_func_obj(m));
    let both = fields(c, &[("A", a, true), ("B", pb, true)]);
    let (o, index, _) = c.lookup_field_or_method(both, false, c.pkg, "x", false);
    assert!(o.is_nil() && index == [1, 0]);
    assert!(c.lookup_field_or_method(both, false, c.pkg, "_", false).0.is_nil());
    // Unexported names of other packages are different.
    let q = c.new_package("q", "q");
    assert!(c.lookup_field_or_method(a, false, q, "x", false).0.is_nil());
    // Fields but no methods are found via a defined pointer type.
    let pa = c.new_pointer(a);
    let dp = named(c, "DP", pa);
    assert!(c.lookup_field_or_method(dp, false, c.pkg, "x", false).0.is_some());
    assert!(c.lookup_field_or_method(dp, false, c.pkg, "M", false).0.is_nil());
}

#[test]
fn unification() {
    let c = &mut checker();
    let (p, q) = (tparam(c, "P", c.any_type), tparam(c, "Q", c.any_type));
    let m = c.new_map(p, q);
    let n = c.new_map(STRING, INT);
    let mut u = Unifier::new(&[p, q], &[], true);
    assert!(u.unify(c, m, n, EXACT));
    assert_eq!(u.inferred(&[p, q]), [STRING, INT]);
    assert!(!u.unify(c, p, INT, EXACT));

    // Joined type parameters share their type.
    let mut u = Unifier::new(&[p, q], &[], true);
    assert!(u.unify(c, p, q, EXACT) && u.unknowns() == 2);
    assert!(u.unify(c, q, INT, EXACT) && u.at(p) == INT && u.unknowns() == 0);

    // Inexact unification looks under defined types and prefers them.
    let (sp, si) = (c.new_slice(p), c.new_slice(INT));
    let my = named(c, "My", si);
    let mut u = Unifier::new(&[p], &[], true);
    assert!(!u.unify(c, sp, my, EXACT));
    assert!(u.unify(c, sp, my, ASSIGN) && u.at(p) == INT);
    let mut u = Unifier::new(&[p], &[], true);
    assert!(u.unify(c, p, si, ASSIGN) && u.unify(c, p, my, ASSIGN) && u.at(p) == my);
    // Element types must match exactly in assignments.
    let (ssp, smy) = (c.new_slice(sp), c.new_slice(my));
    assert!(!Unifier::new(&[p], &[], true).unify(c, ssp, smy, ASSIGN));
    assert!(Unifier::new(&[p], &[], true).unify(c, ssp, smy, INEXACT));

    // Directed channels are preferred.
    let (both, recv) = (c.new_chan(ChanDir::Both, INT), c.new_chan(ChanDir::Recv, INT));
    let mut u = Unifier::new(&[p], &[], true);
    assert!(u.unify(c, p, both, ASSIGN) && u.unify(c, p, recv, ASSIGN) && u.at(p) == recv);

    // An unbound type parameter stands for its core type.
    let core = union(c, &[(true, si)]);
    let r = tparam(c, "R", core);
    let mut u = Unifier::new(&[p], &[], true);
    assert!(u.unify(c, sp, r, ASSIGN) && u.at(p) == INT);

    // Methods of interfaces take part.
    let g = func(c, &[], &[p]);
    let i = iface(c, &[("Get", g)], &[]);
    let t = named(c, "T", BOOL);
    let g = func(c, &[], &[STRING]);
    method(c, t, t, "Get", &[], g);
    let mut u = Unifier::new(&[p], &[], true);
    assert!(u.unify(c, i, t, ASSIGN) && u.at(p) == STRING);
    assert!(!Unifier::new(&[p], &[], false).unify(c, i, t, ASSIGN));
}

fn infer(c: &mut Checker, tparams: &[Ty], targs: &[Ty], params: &[Ty], args: &[Ty]) -> Result<Vec<Ty>, String> {
    let params: Vec<_> = params.iter().map(|t| c.new_param(1, c.pkg, "", *t)).collect();
    let params = c.new_tuple(&params);
    let mut args = args.iter().map(|t| Operand { mode: Mode::Value, typ: *t, ..Operand::default() }).collect();
    let mut err = ErrorDesc::new();
    let r = c.infer(5, tparams, targs, params, &mut args, false, &mut err);
    if r.is_empty() { Err(err.desc[0].1.clone()) } else { Ok(r) }
}

#[test]
fn inference() {
    let c = &mut checker();
    // [S ~[]E, E any](S, func(E) E)
    let e = tparam(c, "E", c.any_type);
    let se = c.new_slice(e);
    let bound = union(c, &[(true, se)]);
    let s = tparam(c, "S", bound);
    let si = c.new_slice(INT);
    let my = named(c, "My", si);
    assert_eq!(infer(c, &[s, e], &[], &[s], &[my]), Ok(vec![my, INT]));
    assert_eq!(infer(c, &[s, e], &[my], &[], &[]), Ok(vec![my, INT]));
    assert_eq!(infer(c, &[s, e], &[], &[s], &[STRING]).unwrap_err(), "S (type string) does not satisfy interface{~[]E}");
    assert_eq!(infer(c, &[s, e], &[], &[], &[]).unwrap_err(), "cannot infer S (declared at a.go:1:1)");

    // A single type in a constraint is the type argument: [A any, B interface{ []A }].
    let a = tparam(c, "A", c.any_type);
    let sa = c.new_slice(a);
    let bound = union(c, &[(false, sa)]);
    let b = tparam(c, "B", bound);
    let r = infer(c, &[a, b], &[INT], &[], &[]).unwrap();
    assert!(r[0] == INT && c.identical(r[1], si));

    // Cycles end: [P interface{ *P }].
    let p = tparam(c, "P", Ty::NIL);
    let pp = c.new_pointer(p);
    c.tparam_mut(p).bound = union(c, &[(false, pp)]);
    assert!(infer(c, &[p], &[], &[], &[]).unwrap_err().starts_with("cannot infer P"));

    // A type parameter is inferred from methods: [G interface{ Get() V }, V any].
    let v = tparam(c, "V", c.any_type);
    let get = func(c, &[], &[v]);
    let bound = iface(c, &[("Get", get)], &[]);
    let g = tparam(c, "G", bound);
    let t = named(c, "T", BOOL);
    let sig = func(c, &[], &[STRING]);
    method(c, t, t, "Get", &[], sig);
    assert_eq!(infer(c, &[g, v], &[], &[g], &[t]), Ok(vec![t, STRING]));

    // Generic function arguments: f[X](func(X) X, X) with id[Y](Y) Y.
    let (x, y) = (tparam(c, "X", c.any_type), tparam(c, "Y", c.any_type));
    let (fx, id) = (func(c, &[x], &[x]), func(c, &[y], &[y]));
    assert_eq!(infer(c, &[x, y], &[], &[fx, x], &[id, INT]), Ok(vec![INT, INT]));
}

#[test]
fn renamed_type_parameters() {
    let c = &mut checker();
    let p = tparam(c, "P", Ty::NIL);
    let s = c.new_slice(p);
    c.tparam_mut(p).bound = union(c, &[(true, s)]);
    let f = func(c, &[p], &[]);
    let (list, g) = c.rename_t_params(1, &[p], f);
    assert!(list[0] != p && c.is_parameterized(&list, g) && !c.is_parameterized(&[p], g));
    let bound = c.tparam(list[0]).bound;
    assert!(c.is_parameterized(&list, bound) && !c.is_parameterized(&[p], bound));
    assert_eq!(c.type_params_string(&[p, p, p]), "P, P, and P");
}

#[test]
fn instantiation_cycles() {
    // func f[P any]() { f[P]() } is fine, f[*P]() is not.
    for (derived, errors) in [(false, 0), (true, 1)] {
        let c = &mut checker();
        let p = tparam(c, "P", c.any_type);
        let targ = if derived { c.new_pointer(p) } else { p };
        c.mono_record_instance(7, &[p], &[targ], &[]);
        c.monomorph();
        assert_eq!(c.errors.len(), errors);
        if derived {
            assert_eq!(c.errors[0].msg, "instantiation cycle:\n\ta.go:1:7: P instantiated as *P");
        }
    }
}

#[test]
fn valid_recursive_instances() {
    // type A[P any] struct { _ B[P] }; type B[P any] struct { _ P }
    let c = &mut checker();
    let generic = |c: &mut Checker, name: &str| {
        let t = named(c, name, Ty::NIL);
        let p = tparam(c, "P", c.any_type);
        c.named_set_type_params(t, &[p]);
        (t, p)
    };
    let ((a, p), (b, q)) = (generic(c, "A"), generic(c, "B"));
    let bp = inst(c, b, &[p]);
    c.named_mut(a).from_rhs = fields(c, &[("_", bp, false)]);
    c.named_mut(b).from_rhs = fields(c, &[("_", q, false)]);
    let t = inst(c, a, &[STRING]);
    let t = inst(c, a, &[t]);
    c.valid_type(t);
    assert!(c.errors.is_empty() && c.named(a).from_rhs != INVALID);
    let l = list_type(c);
    c.valid_type(l);
}

#[test]
fn cleanup() {
    let c = &mut checker();
    let p = tparam(c, "P", INT);
    let t = named(c, "T", INT);
    let l = list_type(c);
    inst(c, l, &[t]);
    for t in std::mem::take(&mut c.cleaners) {
        c.cleanup_type(t);
    }
    assert_eq!(c.named(t).underlying, INT);
    assert!(c.iface(c.tparam(p).bound).implicit);
}

#[test]
fn sizes() {
    let c = &mut checker();
    let i8 = BasicKind::Int8.ty();
    let c128 = BasicKind::Complex128.ty();
    let any = c.any_type;
    let sl = c.new_slice(i8);
    for (t, size, al) in [(i8, 1, 1), (INT, 8, 8), (STRING, 16, 8), (any, 16, 8), (sl, 24, 8), (c128, 16, 8), (BasicKind::Complex64.ty(), 8, 4)] {
        assert_eq!((c.sizeof(t), c.alignof(t)), (size, al), "{}", c.ts(t));
    }
    let s = fields(c, &[("a", i8, false), ("b", INT, false), ("c", i8, false)]);
    assert_eq!((c.sizeof(s), c.alignof(s), c.offsetof(s, &[2])), (24, 8, 16));
    let outer = fields(c, &[("x", i8, false), ("s", s, true)]);
    assert_eq!(c.offsetof(outer, &[1, 1]), 16);
    // A trailing field of size 0 is padded.
    let empty = fields(c, &[]);
    let s = fields(c, &[("a", INT, false), ("z", empty, false)]);
    assert_eq!((c.sizeof(empty), c.sizeof(s)), (0, 16));

    let huge = c.new_array(INT, i64::MAX / 8 + 1);
    let s = fields(c, &[("h", huge, false), ("i", INT, false)]);
    assert_eq!((c.sizeof(huge), c.sizeof(s), c.offsetof(s, &[1])), (-1, -1, -1));
    let Type::Struct { fields: f, .. } = c.ty(s).clone() else { panic!() };
    assert_eq!(c.offsetsof(&f), [0, -1]);
}
