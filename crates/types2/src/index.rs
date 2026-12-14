//! Port of types2/index.go: index and slice expressions.

use crate::constant::{self as constant, Const};
use crate::types::*;
use dyigo_syntax::ast::*;

impl Checker {
    /// If `e` is a valid function instantiation, returns true. Then `x` is the
    /// uninstantiated function and the caller must instantiate it.
    pub fn index_expr(&mut self, x: &mut Operand, e: E) -> bool {
        let ExprKind::Index(operand, indices) = &e.kind else { panic!("not an index expression") };
        let use_indices = |c: &mut Checker| c.use_(&indices.iter().collect::<Vec<E>>());
        self.expr_or_type(x, operand, true);
        // x may be generic

        match x.mode {
            Mode::Invalid => {
                use_indices(self);
                return false;
            }
            Mode::TypExpr => {
                // type instantiation
                x.invalidate();
                x.typ = self.var_type(e);
                if self.is_valid(x.typ) {
                    x.mode = Mode::TypExpr;
                }
                return false;
            }
            Mode::Value => {
                let u = self.underlying(x.typ);
                if matches!(self.ty(u), Type::Signature(s) if !s.tparams.is_empty()) {
                    return true; // function instantiation
                }
            }
            _ => {}
        }

        // x should not be generic at this point, but be safe and check
        self.non_generic(None, x);
        if !x.is_valid() {
            return false;
        }

        // We cannot index on an incomplete type. Indexing dereferences
        // pointers to arrays, and produces values of the element type of maps.
        let mut complete = self.is_complete(x.typ);
        if complete {
            let u = self.underlying(x.typ);
            if let Type::Pointer(t) | Type::Map { elem: t, .. } = *self.ty(u) {
                complete = self.is_complete(t);
            }
        }
        if !complete {
            x.invalidate();
            return false;
        }

        // ordinary index expression
        let mut valid = false;
        let mut length = -1; // valid if >= 0
        let mut map = None; // key and element type
        let u = self.underlying(x.typ);
        let is_param = self.is_type_param(x.typ);
        match *self.ty(u) {
            Type::Basic(kind, _) if kind.info() & IS_STRING != 0 => {
                valid = true;
                if let (Mode::Constant, Some(v)) = (x.mode, &x.val) {
                    length = constant::string_len(v);
                }
                // An indexed string always yields a byte value (not a
                // constant) even if the string and the index are constant.
                x.mode = Mode::Value;
                x.typ = BYTE; // use 'byte' name
            }
            Type::Array { len, elem } => {
                valid = true;
                length = len;
                if x.mode != Mode::Variable {
                    x.mode = Mode::Value;
                }
                x.typ = elem;
            }
            Type::Pointer(base) => {
                let base = self.underlying(base);
                if let Type::Array { len, elem } = *self.ty(base) {
                    valid = true;
                    length = len;
                    x.mode = Mode::Variable;
                    x.typ = elem;
                }
            }
            Type::Slice(elem) => {
                valid = true;
                x.mode = Mode::Variable;
                x.typ = elem;
            }
            Type::Map { key, elem } => map = Some((key, elem)),
            Type::Interface(_) if is_param => {
                if let Some((key, elem, mode, len)) = self.index_type_param(x) {
                    if key.is_some() {
                        map = Some((key, elem));
                    } else {
                        valid = true;
                        length = len;
                        x.mode = mode;
                        x.typ = elem;
                    }
                }
            }
            _ => {}
        }

        if let Some((key, elem)) = map {
            let Some(index) = self.single_index(e) else {
                x.invalidate();
                return false;
            };
            let mut k = Operand::default();
            self.generic_expr(&mut k, index, Ty::NIL);
            self.assignment(&mut k, key, "map index");
            // ok to continue even if indexing failed - map element type is known
            x.mode = Mode::MapIndex;
            x.typ = elem;
            x.expr = Some(e);
            return false;
        }

        if !valid {
            self.error(e.pos, format!("cannot index {}", self.os(x)));
            use_indices(self);
            x.invalidate();
            return false;
        }

        let Some(index) = self.single_index(e) else {
            x.invalidate();
            return false;
        };

        // In pathological (invalid) cases (e.g.: type T1 [][[]T1{}[0][0]]T0)
        // the element type may be accessed before it's set.
        if x.typ.is_nil() {
            x.typ = INVALID;
        }

        self.index(index, length);
        false
    }

    /// Indexing of `x` whose type is a type parameter: key type (NIL if its
    /// types are not maps), element type, mode if not a map, and length or -1.
    fn index_type_param(&mut self, x: &Operand) -> Option<(Ty, Ty, Mode, i64)> {
        let (mut key, mut elem) = (Ty::NIL, Ty::NIL);
        let mut mode = Mode::Variable;
        let mut length = -1;
        let ok = self.under_is(x.typ, &mut |c, u| {
            let mut l = -1;
            let (mut k, mut e) = (Ty::NIL, Ty::NIL);
            match *c.ty(u) {
                Type::Basic(kind, _) if kind.info() & IS_STRING != 0 => {
                    e = BYTE;
                    mode = Mode::Value;
                }
                Type::Array { len, elem } => {
                    (l, e) = (len, elem);
                    if x.mode != Mode::Variable {
                        mode = Mode::Value;
                    }
                }
                Type::Pointer(base) => {
                    let base = c.underlying(base);
                    if let Type::Array { len, elem } = *c.ty(base) {
                        (l, e) = (len, elem);
                    }
                }
                Type::Slice(elem) => e = elem,
                Type::Map { key, elem } => (k, e) = (key, elem),
                _ => {}
            }
            if e.is_nil() {
                return false;
            }
            if elem.is_nil() {
                // first type
                (key, elem, length) = (k, e, l);
                return true;
            }
            // All map keys must be identical; maps don't mix with other types.
            let same_key = if key.is_nil() || k.is_nil() { key == k } else { c.identical(key, k) };
            if !same_key || !c.identical(elem, e) {
                return false;
            }
            // track the minimal length for arrays, if any
            if l >= 0 && l < length {
                length = l;
            }
            true
        });
        ok.then_some((key, elem, mode, length))
    }

    pub fn slice_expr(&mut self, x: &mut Operand, e: E) {
        let ExprKind::Slice(operand, indices) = &e.kind else { panic!("not a slice expression") };
        let full = indices[2].is_some();
        self.expr(None, x, operand);
        if !x.is_valid() {
            self.use_(&indices.iter().flatten().map(|i| &**i).collect::<Vec<E>>());
            return;
        }

        // determine common underlying type cu
        let (mut ct, mut cu) = (Ty::NIL, Ty::NIL);
        let mut has_string = false;
        for (t, mut u) in self.typeset(x.typ) {
            if u.is_nil() {
                self.error(x.pos(), format!("cannot slice {}: no specific type in {}", self.os(x), self.ts(x.typ)));
                cu = Ty::NIL;
                break;
            }
            // Treat strings like byte slices but remember that we saw a string.
            if self.is_string(u) {
                u = self.new_slice(BYTE);
                has_string = true;
            }
            if cu.is_nil() {
                (ct, cu) = (t, u); // first type
                continue;
            }
            // The current type must have the same underlying type as all previous types.
            if !self.identical(cu, u) {
                let msg = format!("cannot slice {}: {} and {} have different underlying types", self.os(x), self.ts(ct), self.ts(t));
                self.error(x.pos(), msg);
                cu = Ty::NIL;
                break;
            }
        }
        if has_string {
            // If we saw a string, proceed with string type,
            // but don't go from untyped string to string.
            cu = BasicKind::String.ty();
            if !self.is_type_param(x.typ) {
                cu = self.underlying(x.typ); // untyped string remains untyped
            }
        }

        // Slicing dereferences a pointer to an array type, so its base type
        // must be complete.
        let u = self.underlying(x.typ);
        if let Type::Pointer(base) = *self.ty(u) {
            if !self.is_complete(base) {
                x.invalidate();
                return;
            }
        }

        let mut valid = false;
        let mut length = -1; // valid if >= 0
        match *self.ty(cu) {
            Type::Nil => {
                // error reported above
                x.invalidate();
                return;
            }
            Type::Basic(kind, _) if kind.info() & IS_STRING != 0 => {
                if let Some(at) = &indices[2] {
                    self.error(at.start(), "invalid operation: 3-index slice of string");
                    x.invalidate();
                    return;
                }
                valid = true;
                if let (Mode::Constant, Some(v)) = (x.mode, &x.val) {
                    length = constant::string_len(v);
                }
                // spec: "For untyped string operands the result
                // is a non-constant value of type string."
                if self.is_untyped(x.typ) {
                    x.typ = BasicKind::String.ty();
                }
            }
            Type::Array { len, elem } => {
                valid = true;
                length = len;
                if x.mode != Mode::Variable {
                    self.error(x.pos(), format!("cannot slice unaddressable value {}", self.os(x)));
                    x.invalidate();
                    return;
                }
                x.typ = self.new_slice(elem);
            }
            Type::Pointer(base) => {
                let base = self.underlying(base);
                if let Type::Array { len, elem } = *self.ty(base) {
                    valid = true;
                    length = len;
                    x.typ = self.new_slice(elem);
                }
            }
            Type::Slice(_) => valid = true, // x.typ doesn't change
            _ => {}
        }

        if !valid {
            self.error(x.pos(), format!("cannot slice {}", self.os(x)));
            x.invalidate();
            return;
        }

        x.mode = Mode::Value;

        // spec: "Only the first index may be omitted; it defaults to 0."
        if full && indices[1].is_none() {
            self.error(e.start(), "invalid syntax tree: 2nd and 3rd index required in 3-index slice");
            x.invalidate();
            return;
        }

        // check indices
        let mut ind = [-1; 3];
        for (i, index) in indices.iter().enumerate() {
            ind[i] = match index {
                Some(index) => {
                    // The "capacity" is only known statically for strings,
                    // arrays, and pointers to arrays, and it is the same as
                    // the length for those types.
                    let max = if length >= 0 { length.saturating_add(1) } else { -1 };
                    self.index(index, max).1
                }
                None if i == 0 => 0,
                None => length, // default is length (== capacity) if known
            };
        }

        // Constant indices must be in range. Only report one error.
        for i in 0..2 {
            for j in i + 1..3 {
                if ind[i] > 0 && ind[j] >= 0 && ind[j] < ind[i] {
                    // ind[j] is less than the length, so it must come from an index expression.
                    let pos = indices[j].as_ref().map_or(0, |e| e.start());
                    self.error(pos, format!("invalid slice indices: {} < {}", ind[j], ind[i]));
                    return;
                }
            }
        }
    }

    /// The single index of the index expression `e`. If there is none, reports
    /// an error; likewise if there are several, but then returns the first.
    pub fn single_index(&mut self, e: E) -> Option<E> {
        let ExprKind::Index(x, indices) = &e.kind else { panic!("not an index expression") };
        match &indices[..] {
            [] => self.error(e.start(), format!("invalid syntax tree: missing index for {}", self.es(x))),
            [_] => {}
            [_, second, ..] => self.error(second.start(), "invalid operation: more than one index"),
        }
        indices.first()
    }

    /// Checks an index expression. If `max` >= 0, it is the upper bound. The
    /// resulting type is the integer type of a valid index, or invalid; the
    /// value is that of a valid constant index, or -1.
    pub fn index(&mut self, index: E, max: i64) -> (Ty, i64) {
        let mut x = Operand::default();
        self.expr(None, &mut x, index);
        if !self.is_valid_index(&mut x, "index", false) {
            return (INVALID, -1);
        }
        if x.mode != Mode::Constant {
            return (x.typ, -1);
        }
        let Some(v) = x.val.as_ref().and_then(constant::int64_val) else { return (INVALID, -1) };
        if max >= 0 && v >= max {
            self.error(x.pos(), format!("invalid argument: index {v} out of bounds [0:{max}]"));
            return (INVALID, -1);
        }
        // 0 <= v [ && v < max ]
        (x.typ, v)
    }

    /// Checks that operand `x` is an integer index value, and if constant not
    /// negative (unless allowed) and representable by int. Otherwise reports an
    /// error, using `what` as context.
    pub fn is_valid_index(&mut self, x: &mut Operand, what: &str, allow_negative: bool) -> bool {
        if !x.is_valid() {
            return false;
        }

        // spec: "a constant index that is untyped is given type int"
        self.convert_untyped(x, BasicKind::Int.ty());
        if !x.is_valid() {
            return false;
        }

        // spec: "the index x must be of integer type or an untyped constant"
        if !self.all_integer(x.typ) {
            self.error(x.pos(), format!("invalid argument: {what} {} must be integer", self.os(x)));
            return false;
        }

        if x.mode == Mode::Constant {
            let val = x.val.clone().unwrap_or(Const::Unknown);
            // spec: "a constant index must be non-negative ..."
            if !allow_negative && constant::sign(&val) < 0 {
                self.error(x.pos(), format!("invalid argument: {what} {} must not be negative", self.os(x)));
                return false;
            }
            // spec: "... and representable by a value of type int"
            match self.representable_const(&val, BasicKind::Int) {
                Some(v) => x.val = Some(v),
                None => {
                    self.error(x.pos(), format!("invalid argument: {what} {} overflows int", self.os(x)));
                    return false;
                }
            }
        }

        true
    }
}
