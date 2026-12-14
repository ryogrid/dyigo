//! Port of types2/interface.go.

use crate::types::*;
use dyigo_syntax::ast::*;
use std::rc::Rc;

impl Checker {
    pub fn iface_type_set(&mut self, t: Ty) -> Rc<TypeSet> {
        self.compute_interface_type_set(0, t)
    }
    /// A complete interface made from `methods`, which may get their receiver
    /// set, and `embeddeds`.
    pub fn new_interface_type(&mut self, methods: &[ObjId], embeddeds: &[Ty]) -> Ty {
        if methods.is_empty() && embeddeds.is_empty() {
            return self.empty_interface;
        }
        let typ = self.new_type(Type::Interface(Interface::default()));
        for m in methods {
            let Object { pos, pkg, typ: sig, .. } = *self.obj(*m);
            if self.sig(sig).recv.is_nil() {
                let recv = self.new_var(VarKind::RecvVar, pos, pkg, "", typ);
                self.sig_mut(sig).recv = recv;
            }
        }
        let mut methods = methods.to_vec();
        self.sort_methods(&mut methods);
        let it = self.iface_mut(typ);
        it.methods = methods;
        it.embeddeds = embeddeds.to_vec();
        it.complete = true;
        typ
    }
    /// An interface still to be set up.
    pub fn new_interface(&mut self) -> Ty {
        let t = self.new_type(Type::Interface(Interface::default()));
        self.needs_cleanup(t);
        t
    }
    /// Is `t` the empty interface?
    pub fn iface_empty(&mut self, t: Ty) -> bool {
        let s = self.iface_type_set(t);
        self.tset_is_all(&s)
    }
    /// Is each type of the type set of `t` comparable?
    pub fn iface_is_comparable(&mut self, t: Ty) -> bool {
        let s = self.iface_type_set(t);
        self.tset_is_comparable(&s, None)
    }
    /// Is `t` fully described by its methods, i.e. usable outside of constraints?
    pub fn iface_is_method_set(&mut self, t: Ty) -> bool {
        let s = self.iface_type_set(t);
        self.tset_is_method_set(&s)
    }
    pub fn iface_cleanup(&mut self, t: Ty) {
        self.iface_type_set(t);
        self.iface_mut(t).embed_pos = vec![];
    }
    /// Sets up `ityp` from the syntax. `def` is the type name being declared, or NIL.
    pub fn interface_type(&mut self, ityp: Ty, iface: E, def: ObjId) {
        let ExprKind::InterfaceType(elems) = &iface.kind else { panic!("not an interface type") };
        for el in elems {
            let (name, ftyp) = match el {
                InterfaceElem::Embedded(x) => {
                    let t = self.parse_union(x);
                    let it = self.iface_mut(ityp);
                    it.embeddeds.push(t);
                    it.embed_pos.push(x.start());
                    continue;
                }
                InterfaceElem::Method(name, ftyp) => (name, ftyp),
            };
            if name.name == "_" {
                self.error(name.pos, "methods must have a unique non-blank name");
                continue;
            }
            // The syntax tree has no expression for the method's signature. Make
            // one, so that it is checked like any other function type.
            let x: E = Box::leak(Box::new(Expr { id: ExprId::MAX, pos: ftyp.pos, op: ftyp.pos, end: ftyp.pos, kind: ExprKind::FuncType(ftyp.clone()) }));
            let typ = self.typ(x);
            if !matches!(self.ty(typ), Type::Signature(_)) {
                if self.is_valid(typ) {
                    self.error(ftyp.pos, format!("{} is not a method signature", self.ts(typ)));
                }
                continue;
            }
            // A named receiver type makes better error messages.
            let mut recv_typ = ityp;
            if def.is_some() {
                let named = self.as_named(self.obj_type(def));
                if named.is_some() {
                    recv_typ = named;
                }
            }
            let recv = self.new_var(VarKind::RecvVar, name.pos, self.pkg, "", recv_typ);
            self.sig_mut(typ).recv = recv;
            let m = self.new_func(name.pos, self.pkg, &name.name, typ);
            self.record_def(name, m);
            self.iface_mut(ityp).methods.push(m);
        }

        // From here on the type set may be computed.
        let mut methods = std::mem::take(&mut self.iface_mut(ityp).methods);
        self.sort_methods(&mut methods);
        let it = self.iface_mut(ityp);
        it.methods = methods;
        it.complete = true;
        if it.methods.is_empty() && it.embeddeds.is_empty() {
            it.tset = Some(Rc::new(TypeSet::top()));
            return;
        }
        // Do so soon, to report any errors.
        self.later(move |c| {
            c.compute_interface_type_set(iface.pos, ityp);
        });
    }
}
