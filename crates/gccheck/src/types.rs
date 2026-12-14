//! The checks of `checkFiles` in noder/irgen.go that follow the type checker.

use crate::is_not_in_heap;
use crate::walk::{self, Node};
use dyigo_syntax::ast::*;
use dyigo_syntax::Error;
use dyigo_types2::{Checker, Ty, Type};
use dyigo_syntax::hash::HashMap;

/// Finds cycles through anonymous interfaces (go.dev/issue/56103).
pub fn interface_cycles(c: &mut Checker, files: &[&'static File]) -> Vec<Error> {
    let mut errors = vec![];
    let mut finder = CycleFinder { c, cyclic: HashMap::default() };
    walk::files(files, &mut |n| {
        let Node::Expr(e @ Expr { kind: ExprKind::InterfaceType(_), .. }) = n else { return true };
        let Some(t) = finder.c.info.types.get(&e.id).map(|t| t.typ) else { return false };
        let t = finder.c.unalias(t);
        if finder.has_cycle(t) {
            let msg = "invalid recursive type: anonymous interface refers to itself (see https://go.dev/issue/56103)";
            errors.push(Error { pos: e.pos, msg: msg.into() });
            // Suppress duplicate errors.
            finder.cyclic.values_mut().for_each(|v| *v = false);
        }
        false
    });
    errors
}

struct CycleFinder<'a> {
    c: &'a mut Checker,
    cyclic: HashMap<Ty, bool>,
}

impl CycleFinder<'_> {
    fn has_cycle(&mut self, t: Ty) -> bool {
        // All methods, so that embedded interfaces are expanded.
        let set = self.c.iface_type_set(t);
        set.methods.iter().any(|m| self.visit(self.c.obj_type(*m)))
    }

    fn visit(&mut self, t: Ty) -> bool {
        let t = self.c.unalias(t);
        match self.c.ty(t).clone() {
            Type::Pointer(e) | Type::Slice(e) | Type::Array { elem: e, .. } | Type::Chan { elem: e, .. } => self.visit(e),
            Type::Map { key, elem } => self.visit(key) || self.visit(elem),
            Type::Struct { fields: v, .. } | Type::Tuple(v) => v.iter().any(|o| self.visit(self.c.obj_type(*o))),
            Type::Signature(s) => s.params.iter().chain(&*s.results).any(|o| self.visit(self.c.obj_type(*o))),
            Type::Interface(i) => {
                if i.methods.is_empty() && i.embeddeds.is_empty() {
                    return false;
                }
                if let Some(x) = self.cyclic.get(&t) {
                    return *x;
                }
                self.cyclic.insert(t, true);
                if self.has_cycle(t) {
                    return true;
                }
                self.cyclic.insert(t, false);
                false
            }
            // Named types cannot be part of an anonymous cycle.
            _ => false,
        }
    }
}

/// Types that Go must not allocate cannot be type arguments (go.dev/issue/54765).
pub fn type_arguments(c: &mut Checker, files: &[&'static File]) -> Vec<Error> {
    let here = |p: &u32| files.iter().any(|f| (f.pos..=f.eof).contains(p));
    let all: Vec<_> = c.info.instances.iter().filter(|i| here(i.0)).map(|(p, i)| (*p, i.0.clone())).collect();
    let mut errors = vec![];
    for (pos, targs) in all {
        for t in targs.iter() {
            if is_not_in_heap(c, *t) {
                let msg = format!("cannot use incomplete (or unallocatable) type as a type argument: {}", full_name(c, *t));
                errors.push(Error { pos, msg });
            }
        }
    }
    errors
}

/// `%v` of a types2 type has package paths rather than names.
fn full_name(c: &Checker, t: Ty) -> String {
    let mut w = dyigo_types2::typestring::TypeWriter::new(c, dyigo_types2::typestring::Qualifier::Full);
    w.typ(t);
    w.buf
}

/// Nor can they be in declared map and channel types.
pub fn declared_types(c: &mut Checker, files: &[&'static File]) -> Vec<Error> {
    let mut errors = vec![];
    walk::files(files, &mut |n| {
        let Node::Decl(Decl::Type(d), _) = n else { return true };
        let Some(t) = c.info.types.get(&d.ty.id).map(|t| t.typ) else { return true };
        let mut err = |msg: &str| errors.push(Error { pos: d.ty.pos, msg: msg.into() });
        match (&d.ty.kind, c.ty(t).clone()) {
            (ExprKind::MapType(..), Type::Map { key, elem }) => {
                if is_not_in_heap(c, key) {
                    err("incomplete (or unallocatable) map key not allowed");
                }
                if is_not_in_heap(c, elem) {
                    err("incomplete (or unallocatable) map value not allowed");
                }
            }
            (ExprKind::ChanType(..), Type::Chan { elem, .. }) if is_not_in_heap(c, elem) => {
                err("chan of incomplete (or unallocatable) type not allowed");
            }
            _ => {}
        }
        true
    });
    errors
}
