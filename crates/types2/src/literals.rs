//! Port of types2/literals.go.

use crate::constant::{self as constant, Const};
use crate::expr::{as_ident, key_val, KeyVal};
use crate::store::is_exported;
use crate::types::*;
use crate::version::{GO1_13, GO1_27};
use dyigo_syntax::ast::*;
use dyigo_syntax::hash::{HashMap, HashSet};
use std::collections::BTreeMap;

/// Maps paths to fields. Two paths collide if one is a prefix of the other
/// (trie.go).
#[derive(Default)]
struct FieldTrie(BTreeMap<Vec<usize>, ObjId>);

impl FieldTrie {
    /// On a collision the trie is unchanged, and the result is a colliding
    /// field and the length of the common prefix.
    fn insert(&mut self, path: &[usize], fld: ObjId) -> Option<(ObjId, usize)> {
        for n in 1..=path.len() {
            if let Some(alt) = self.0.get(&path[..n]) {
                return Some((*alt, n));
            }
        }
        if let Some((p, alt)) = self.0.range(path.to_vec()..).next() {
            if p.starts_with(path) {
                return Some((*alt, path.len()));
            }
        }
        self.0.insert(path.to_vec(), fld);
        None
    }
}

impl Checker {
    /// Reports an error if a numeric literal is not compatible with the
    /// current language version.
    pub fn lang_compat(&mut self, lit: E) {
        let (ExprKind::Int(s) | ExprKind::Float(s) | ExprKind::Imag(s)) = &lit.kind else { return };
        if s.len() <= 2 || self.allow_version(GO1_13) {
            return;
        }
        let what = match s.as_bytes() {
            _ if s.contains('_') => "underscore in numeric literal",
            [b'0', b'b' | b'B', ..] => "binary literal",
            [b'0', b'o' | b'O', ..] => "0o/0O-style octal literal",
            [b'0', b'x' | b'X', ..] if !matches!(lit.kind, ExprKind::Int(_)) => "hexadecimal floating-point literal",
            _ => return,
        };
        self.version_error(lit.start(), GO1_13, what);
    }

    pub fn basic_lit(&mut self, x: &mut Operand, e: E) {
        if let ExprKind::Int(s) | ExprKind::Float(s) | ExprKind::Imag(s) = &e.kind {
            self.lang_compat(e);
            // Excessively long literals are not meaningful and would take
            // a lot of time to convert. The limit is generous.
            const LIMIT: usize = 10000;
            if s.len() > LIMIT {
                self.error(e.start(), format!("excessively long constant: {}... ({} chars)", &s[..10], s.len()));
                x.invalidate();
                return;
            }
        }
        let (kind, val) = match &e.kind {
            ExprKind::Int(s) => (BasicKind::UntypedInt, constant::make_int_literal(s)),
            ExprKind::Float(s) => (BasicKind::UntypedFloat, constant::make_float_literal(s)),
            ExprKind::Imag(s) => (BasicKind::UntypedComplex, constant::make_imag_literal(s)),
            ExprKind::Char(c) => (BasicKind::UntypedRune, Const::int((*c).into())),
            ExprKind::Str(s) => (BasicKind::UntypedString, Const::str(s)),
            k => panic!("not a literal: {k:?}"),
        };
        if val.is_unknown() {
            // The parser already establishes syntactic correctness.
            // If we reach here it's because of number under-/overflow.
            self.error(e.start(), format!("malformed constant: {}", self.es(e)));
            x.invalidate();
            x.typ = INVALID;
            return;
        }
        *x = Operand { mode: Mode::Constant, expr: Some(e), typ: kind.ty(), val: Some(val), ..*x };
        // Ensure that integer values don't overflow (go.dev/issue/54280).
        self.overflow(x, self.op_pos(e));
    }

    pub fn func_lit(&mut self, x: &mut Operand, e: E) {
        let ExprKind::FuncLit { sig: ftyp, body } = &e.kind else { panic!("not a function literal") };
        // The type of a literal is not an expression of its own in the syntax
        // tree. The copy has the same positions and expression ids.
        let texpr = Expr { id: ExprId::MAX, pos: e.pos, op: e.pos, end: e.end, kind: ExprKind::FuncType(ftyp.clone()) };
        let sig = self.typ(Box::leak(Box::new(texpr)));
        let Type::Signature(s) = self.ty(sig) else {
            self.error(e.start(), format!("invalid syntax tree: invalid function literal {}", self.es(e)));
            x.invalidate();
            return;
        };
        // Set the scope's extent to the complete "func (...) {...}".
        let scope = s.scope;
        let scope = self.scope_mut(scope);
        scope.pos = e.pos;
        scope.end = body.end + 1;
        if !self.conf.ignore_func_bodies {
            // Anonymous functions are considered part of the init expression or
            // function declaration which contains them.
            let decl = self.env.decl;
            let iota = self.env.iota.clone();
            // Don't type-check right away because the function may be part of a
            // type definition to which the function body refers. Instead,
            // type-check as soon as possible, but before the enclosing scope
            // contents changes (go.dev/issue/22992).
            self.later(move |c| c.func_body(decl, sig, body, iota));
        }
        x.mode = Mode::Value;
        x.typ = sig;
    }

    pub fn composite_lit(&mut self, x: &mut Operand, e: E, hint: Ty) {
        let ExprKind::CompositeLit { ty, elems } = &e.kind else { panic!("not a composite literal") };
        let no_cond = &mut |_: &mut Checker, _, _| None;
        let typ;
        let mut base;
        let mut is_elem = false; // element of an enclosing composite literal

        if let Some(t) = ty {
            typ = match &t.kind {
                // [...]T array types may only appear with composite literals.
                // Create an array with unknown length (-1) and finish setting
                // it up after analyzing the literal.
                ExprKind::ArrayType(ArrayLen::Auto, elem) => {
                    let elem = self.var_type(elem);
                    self.new_array(elem, -1)
                }
                _ => self.typ(t),
            };
            base = typ;
        } else if hint.is_some() {
            // no composite literal type present - use hint (element type of enclosing type)
            typ = hint;
            base = typ;
            // *T implies &T{}
            if let Ok(u) = self.common_under(base, no_cond) {
                if let (b, true) = self.deref(u) {
                    base = b;
                }
            }
            is_elem = true;
        } else {
            self.error(e.start(), "missing type in composite literal");
            // continue with invalid type so that elements are "used"
            typ = INVALID;
            base = typ;
        }

        // We cannot create a literal of an incomplete type.
        if !self.is_complete(base) {
            x.invalidate();
            return;
        }

        let utyp = self.common_under(base, no_cond).unwrap_or(Ty::NIL);
        match self.ty(utyp).clone() {
            Type::Struct { fields, .. } => match elems.first() {
                None => {}
                Some(Element { key: Some(_), .. }) => self.keyed_struct_lit(x, elems, utyp, base),
                Some(_) => self.positional_struct_lit(x, e, elems, &fields, base),
            },
            Type::Array { len, elem } => {
                let n = self.indexed_elts(elems, elem, len);
                // Set an unknown length: that of a [...]T array, or of an
                // array [n]T where n is invalid, whose length we guess.
                if len < 0 {
                    if let Type::Array { len, .. } = self.ty_mut(utyp) {
                        *len = n;
                    }
                    // There is nothing to record for an omitted type.
                    if let Some(t) = ty {
                        self.record_type_and_value(t, Mode::TypExpr, utyp, &Const::Unknown);
                    }
                }
            }
            Type::Slice(elem) => {
                self.indexed_elts(elems, elem, -1);
            }
            Type::Map { key, elem } => self.map_lit(x, elems, key, elem),
            _ => {
                // Don't use keys: we can't know if they are struct fields.
                for elem in elems {
                    self.use_(&[&elem.value]);
                }
                // if utyp is invalid, an error was reported before
                if self.is_valid(utyp) {
                    let qualifier = if is_elem { " element" } else { "" };
                    let cause = if utyp.is_nil() { " (no common underlying type)" } else { "" };
                    self.error(e.start(), format!("invalid composite literal{qualifier} type {}{cause}", self.ts(typ)));
                    x.invalidate();
                    return;
                }
            }
        }

        x.mode = Mode::Value;
        x.typ = typ;
    }

    // Convention for error messages on invalid struct literals: we mention the
    // struct type only if it clarifies the error.

    /// All elements must have keys.
    fn keyed_struct_lit(&mut self, x: &mut Operand, elems: &'static [Element], utyp: Ty, base: Ty) {
        let mut visited = FieldTrie::default();
        for elem in elems {
            let Some(key) = &elem.key else {
                self.error(elem.value.start(), "mixture of field:value and value elements in struct literal");
                continue;
            };
            let pos = key.start();
            // Do all possible checks early (before exiting due to errors)
            // so we don't drop information on the floor.
            self.generic_expr(x, &elem.value, Ty::NIL);
            let Some(name) = as_ident(key) else {
                self.error(pos, format!("invalid field name {} in struct literal", self.es(key)));
                continue;
            };
            let (fld, index, indirect) = self.lookup_field_or_method(utyp, false, self.pkg, &name.name, false);
            if fld.is_nil() {
                let (alt, ..) = self.lookup_field_or_method(utyp, false, self.pkg, &name.name, true);
                let msg = self.lookup_error(base, &name.name, alt, true);
                self.error(pos, msg);
                continue;
            }
            if !self.is_var(fld) {
                self.error(pos, format!("{} is not a field", name.name));
                continue;
            }
            if index.len() > 1 && !self.allow_version(GO1_27) {
                let what = format!("use of promoted field {} in struct literal of type {}", self.field_path(utyp, &index), self.ts(base));
                self.verify_version(pos, GO1_27, &what);
                continue;
            }
            if indirect {
                self.error(pos, format!("invalid implicit pointer indirection to reach {}", name.name));
                continue;
            }
            self.record_use(name, fld);
            let ftyp = self.obj_type(fld);
            self.assignment(x, ftyp, "struct literal");
            if let Some((alt, n)) = visited.insert(&index, fld) {
                let (name, alt_name) = (self.name(fld), self.name(alt));
                let msg = if fld == alt {
                    format!("duplicate field name {name} in struct literal")
                } else if n < index.len() {
                    format!("cannot specify promoted field {name} and enclosing embedded field {alt_name}")
                } else {
                    format!("cannot specify embedded field {name} and enclosed promoted field {alt_name}")
                };
                self.error(pos, msg);
            }
        }
    }

    /// No element must have a key.
    fn positional_struct_lit(&mut self, x: &mut Operand, e: E, elems: &'static [Element], fields: &[ObjId], base: Ty) {
        let unexported = |c: &Checker, f: ObjId| !is_exported(&c.obj(f).name) && c.obj(f).pkg != c.pkg;
        for (i, elem) in elems.iter().enumerate() {
            if let Some(key) = &elem.key {
                self.error(key.start(), "mixture of field:value and value elements in struct literal");
                continue;
            }
            self.generic_expr(x, &elem.value, Ty::NIL);
            let Some(&fld) = fields.get(i) else {
                self.error(x.pos(), format!("too many values in struct literal of type {}", self.ts(base)));
                break; // cannot continue
            };
            if unexported(self, fld) {
                let msg = format!("implicit assignment to unexported field {} in struct literal of type {}", self.name(fld), self.ts(base));
                self.error(x.pos(), msg);
                continue;
            }
            let ftyp = self.obj_type(fld);
            self.assignment(x, ftyp, "struct literal");
        }
        if elems.len() < fields.len() {
            let hint = if fields.iter().any(|f| unexported(self, *f)) {
                " (type has unexported fields - use key:value pairs)"
            } else {
                ""
            };
            self.error(e.end, format!("too few values in struct literal of type {}{hint}", self.ts(base)));
        }
    }

    fn map_lit(&mut self, x: &mut Operand, elems: &'static [Element], key_type: Ty, elem_type: Ty) {
        // If the map key type is an interface (but not a type parameter), the
        // type of a constant key matters when checking for duplicates.
        let key_is_interface = self.is_non_type_param_interface(key_type);
        let mut visited: HashMap<KeyVal, Vec<Ty>> = HashMap::default();
        for elem in elems {
            let Some(key) = &elem.key else {
                self.error(elem.value.start(), "missing key in map literal");
                continue;
            };
            self.generic_expr(x, key, key_type);
            self.assignment(x, key_type, "map literal");
            if !x.is_valid() {
                continue;
            }
            if let (Mode::Constant, Some(val)) = (x.mode, &x.val) {
                if let Some(k) = key_val(val) {
                    let seen = visited.get(&k).cloned();
                    let duplicate = match &seen {
                        Some(types) if key_is_interface => types.iter().any(|t| self.identical(*t, x.typ)),
                        _ => seen.is_some(),
                    };
                    visited.entry(k).or_default().push(x.typ);
                    if duplicate {
                        self.error(x.pos(), format!("duplicate key {val} in map literal"));
                        continue;
                    }
                }
            }
            self.generic_expr(x, &elem.value, elem_type);
            self.assignment(x, elem_type, "map literal");
        }
    }

    /// Checks the elements of an array or slice literal against its element
    /// type, and their indices against the length if known (`length` >= 0).
    /// Returns the length of the literal (maximum index value + 1).
    pub fn indexed_elts(&mut self, elts: &'static [Element], typ: Ty, length: i64) -> i64 {
        let mut visited = HashSet::default();
        let (mut index, mut max) = (0i64, 0);
        for elem in elts {
            let pos = elem.key.as_ref().unwrap_or(&elem.value).start();
            // determine and check index
            let mut valid_index = false;
            if let Some(key) = &elem.key {
                let (t, i) = self.index(key, length);
                if self.is_valid(t) {
                    if i >= 0 {
                        index = i;
                        valid_index = true;
                    } else {
                        self.error(pos, format!("index {} must be integer constant", self.es(key)));
                    }
                }
            } else if length >= 0 && index >= length {
                self.error(pos, format!("index {index} is out of bounds (>= {length})"));
            } else {
                valid_index = true;
            }

            // if we have a valid index, check for duplicate entries
            if valid_index && !visited.insert(index) {
                self.error(pos, format!("duplicate index {index} in array or slice literal"));
            }
            index = index.wrapping_add(1);
            max = max.max(index);

            // check element against composite literal element type
            let mut x = Operand::default();
            self.generic_expr(&mut x, &elem.value, typ);
            self.assignment(&mut x, typ, "array or slice literal");
        }
        max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_trie() {
        let mut t = FieldTrie::default();
        assert_eq!(t.insert(&[1, 2], ObjId(1)), None);
        assert_eq!(t.insert(&[1, 3], ObjId(2)), None);
        assert_eq!(t.insert(&[2], ObjId(3)), None);
        assert_eq!(t.insert(&[1, 2], ObjId(4)), Some((ObjId(1), 2)));
        assert_eq!(t.insert(&[1], ObjId(5)), Some((ObjId(1), 1)));
        assert_eq!(t.insert(&[2, 0], ObjId(6)), Some((ObjId(3), 1)));
        assert_eq!(t.insert(&[0], ObjId(7)), None);
    }
}
