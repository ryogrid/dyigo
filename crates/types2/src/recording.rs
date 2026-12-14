//! Port of types2/recording.go: collects the facts in `Info`.

use crate::constant::Const;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;

impl Checker {
    /// Records the type of `x.expr`, or remembers it until the type is known
    /// if it is untyped.
    pub fn record(&mut self, x: &mut Operand) {
        let Some(e) = x.expr else { return };
        let typ = match x.mode {
            Mode::Invalid => INVALID,
            Mode::NoValue => Ty::NIL, // the empty tuple
            _ => x.typ,
        };
        let val = match (x.mode, &x.val) {
            (Mode::Constant, Some(v)) => v.clone(),
            _ => Const::Unknown,
        };
        if typ.is_some() && self.is_untyped(typ) {
            self.remember_untyped(e, false, x.mode, typ, &val);
        } else {
            self.record_type_and_value(e, x.mode, typ, &val);
        }
    }

    /// Records what is still untyped at the end of a package: operands of
    /// constant expressions, and constants that are never converted.
    pub fn record_untyped(&mut self) {
        for (id, info) in std::mem::take(&mut self.untyped) {
            self.set_type(id, info.mode, info.typ, info.val.unwrap_or(Const::Unknown));
        }
    }

    /// `val` only matters if `mode` is `Constant`; pass `Const::Unknown` otherwise.
    pub fn record_type_and_value(&mut self, x: E, mode: Mode, typ: Ty, val: &Const) {
        if mode != Mode::Invalid {
            self.set_type(x.id, mode, typ, val.clone());
        }
    }
    fn set_type(&mut self, id: ExprId, mode: Mode, typ: Ty, val: Const) {
        let val = (mode == Mode::Constant).then_some(val);
        self.info.types.insert(id, TypeAndValue { mode, typ, val });
    }

    /// Records the signature of a call of the built-in `f`, a possibly
    /// parenthesized and possibly qualified identifier.
    pub fn record_builtin_type(&mut self, mut f: E, sig: Ty) {
        loop {
            self.record_type_and_value(f, Mode::Builtin, sig, &Const::Unknown);
            match &f.kind {
                ExprKind::Paren(x) => f = x,
                _ => return,
            }
        }
    }

    /// Updates recorded types to reflect that `x` is used in a comma-ok
    /// context, and therefore has a tuple type.
    pub fn record_comma_ok_types(&mut self, mut x: E, a: &mut Vec<Operand>) {
        if !a[0].is_valid() {
            return;
        }
        let (t0, t1) = (a[0].typ, a[1].typ);
        loop {
            let v0 = self.new_var(VarKind::LocalVar, x.pos, self.pkg, "", t0);
            let v1 = self.new_var(VarKind::LocalVar, x.pos, self.pkg, "", t1);
            let tuple = self.new_tuple(&[v0, v1]);
            self.info.types.get_mut(&x.id).expect("comma-ok expression was recorded").typ = tuple;
            match &x.kind {
                ExprKind::Paren(p) => x = p,
                _ => return,
            }
        }
    }

    /// Records the instantiation of the generic function or type denoted by
    /// `expr`: an identifier, a selector, or an index expression of one.
    pub fn record_instance(&mut self, expr: E, targs: &[Ty], typ: Ty) {
        let operand = match &expr.kind {
            ExprKind::Index(x, _) => x,
            _ => expr,
        };
        let pos = match &operand.kind {
            ExprKind::Ident(_) => operand.pos,
            ExprKind::Selector(_, sel) => sel.pos,
            _ => panic!("instantiated identifier not found: {}", self.es(expr)),
        };
        // For an instance of a method value or expression, put the receiver back.
        let mut typ = typ;
        if let Type::Signature(s) = self.ty(typ) {
            let mut s = s.clone();
            match std::mem::take(&mut s.recvold) {
                RecvOld::None => {}
                RecvOld::Recv(recv) => {
                    s.recv = recv;
                    typ = self.new_signature(s);
                }
                RecvOld::FirstParam => {
                    s.recv = s.params[0];
                    s.params = s.params[1..].into();
                    typ = self.new_signature(s);
                }
            }
        }
        self.info.instances.insert(pos, (targs.into(), typ));
    }

    /// `obj` is NIL for symbolic variables of type switches.
    pub fn record_def(&mut self, id: &'static Ident, obj: ObjId) {
        self.info.defs.insert(id.pos, obj);
    }
    pub fn record_use(&mut self, id: &'static Ident, obj: ObjId) {
        self.record_use_at(id.pos, obj);
    }
    pub fn record_implicit(&mut self, pos: Pos, obj: ObjId) {
        self.info.implicits.insert(pos, obj);
    }
    /// `x` is a selector expression.
    pub fn record_selection(&mut self, x: E, kind: SelectionKind, recv: Ty, obj: ObjId, index: Vec<usize>, indirect: bool) {
        if let ExprKind::Selector(_, sel) = &x.kind {
            self.record_use_at(sel.pos, obj);
        }
        self.info.selections.insert(x.id, Selection { kind, recv, obj, index, indirect });
    }
}
