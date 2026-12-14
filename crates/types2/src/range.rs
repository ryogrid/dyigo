//! Port of types2/range.go.

use crate::constant::Const;
use crate::expr::as_ident;
use crate::types::*;
use crate::version::{GO1_22, GO1_23};
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;

impl Checker {
    /// Type-checks a range statement `for s_key, s_value = range range_var {...}`.
    /// `is_def` indicates a short variable declaration (:=). If that declares
    /// no variables, an error is reported at `no_new_var_pos`.
    pub fn range_stmt(
        &mut self, inner: u32, range_stmt: &'static Stmt, no_new_var_pos: Pos, s_key: Option<E>, s_value: Option<E>, s_extra: Option<E>,
        range_var: E, is_def: bool,
    ) {
        let StmtKind::Range { body, .. } = &range_stmt.kind else { panic!("not a range statement") };

        // check expression to iterate over
        let mut x = Operand::default();
        self.env.has_call_or_recv = false;
        self.expr(None, &mut x, range_var);

        // From the spec:
        //   The range expression x is evaluated before beginning the loop,
        //   with one exception: if at most one iteration variable is present
        //   and x or len(x) is constant, the range expression is not evaluated.
        if x.is_valid() && s_value.is_none() && !self.env.has_call_or_recv {
            let u = self.underlying(x.typ);
            let a = self.array_ptr_deref(u);
            if let Type::Array { len, .. } = *self.ty(a) {
                // Override the type of the expression inside parentheses to be
                // an integer constant, and thus side effects will not be computed.
                self.record(&mut Operand {
                    mode: Mode::Constant,
                    expr: Some(crate::expr::unparen(range_var)),
                    typ: BasicKind::Int.ty(),
                    val: Some(Const::int(len)),
                    id: x.id,
                });
            }
        }

        // determine key/value types
        let (mut key, mut val) = (Ty::NIL, Ty::NIL);
        if x.is_valid() {
            let (k, v, cause, ok) = self.range_key_val(x.typ);
            if !ok {
                let cause = if cause.is_empty() { cause } else { format!(": {cause}") };
                self.soft_error(x.pos(), format!("cannot range over {}{cause}", self.os(&x)));
            } else if let (true, Some(e)) = (k.is_nil(), s_key) {
                self.soft_error(e.start(), format!("range over {} permits no iteration variables", self.os(&x)));
            } else if let (true, Some(e)) = (v.is_nil(), s_value) {
                self.soft_error(e.start(), format!("range over {} permits only one iteration variable", self.os(&x)));
            } else if let Some(e) = s_extra {
                self.soft_error(e.start(), "range clause permits at most two iteration variables");
            }
            (key, val) = (k, v);
        }

        // Open the for-statement block scope now, after the range clause.
        // Iteration variables declared with := need to go in this scope.
        self.env.scope = self.new_scope(self.env.scope, range_stmt.pos, body.end + 1);

        // Check assignment to/declaration of iteration variables.
        let lhs = [(s_key, key), (s_value, val)];
        let range_over_int = self.is_integer(x.typ);
        if is_def {
            // short variable declaration
            let mut vars = vec![];
            for (lhs, typ) in lhs {
                let Some(lhs) = lhs else { continue };

                // declare new variable
                let obj = if let Some(ident) = as_ident(lhs) {
                    let obj = self.new_var(VarKind::LocalVar, ident.pos, self.pkg, &ident.name, Ty::NIL);
                    self.record_def(ident, obj);
                    // _ variables don't count as new variables
                    if ident.name != "_" {
                        vars.push(obj);
                    }
                    obj
                } else {
                    self.error(lhs.start(), format!("invalid syntax tree: cannot declare {}", self.es(lhs)));
                    self.new_var(VarKind::LocalVar, lhs.pos, self.pkg, "_", Ty::NIL) // dummy variable
                };

                // initialize lhs iteration variable, if any
                if typ.is_nil() || typ == INVALID {
                    self.obj_mut(obj).typ = INVALID;
                    self.used_vars.insert(obj); // don't complain about unused variable
                    continue;
                }
                if range_over_int {
                    self.init_var(obj, &mut x, "range clause");
                } else {
                    // We don't have a better rhs expression to use here than lhs.
                    // The error is on the variable: use "assignment" not "range clause".
                    let mut y = Operand { mode: Mode::Value, expr: Some(lhs), typ, ..Operand::default() };
                    self.init_var(obj, &mut y, "assignment");
                }
            }

            // declare variables
            if vars.is_empty() {
                self.error(no_new_var_pos, "no new variables on left side of :=");
            }
            for obj in vars {
                self.declare(self.env.scope, None /* recorded above */, obj, body.pos);
            }
        } else if s_key.is_some() {
            // ordinary assignment
            for (lhs, typ) in lhs {
                let Some(lhs) = lhs else { continue };
                if typ.is_nil() || typ == INVALID {
                    continue;
                }
                if range_over_int {
                    self.assign_var(lhs, None, Some(&mut x), "range clause");
                    // If the assignment succeeded, if x was untyped before, it now
                    // has a type inferred via the assignment. It must be an integer.
                    if x.is_valid() && !self.is_integer(x.typ) {
                        self.soft_error(lhs.start(), format!("cannot use iteration variable of type {}", self.ts(x.typ)));
                    }
                } else {
                    let mut y = Operand { mode: Mode::Value, expr: Some(lhs), typ, ..Operand::default() };
                    self.assign_var(lhs, None, Some(&mut y), "assignment");
                }
            }
        } else if range_over_int {
            // Without iteration variables check the assignment _ = x, which
            // ensures that an untyped x can be converted to its default type.
            self.assignment(&mut x, Ty::NIL, "range clause");
        }

        self.block_stmt(inner, body);

        self.close_scope();
    }

    /// `rangeKeyVal`: (key, value, cause, ok) for ranging over an expression of
    /// type `orig`; key and value may be NIL. If it is not permitted, ok is
    /// false and there may be a cause.
    pub fn range_key_val(&mut self, orig: Ty) -> (Ty, Ty, String, bool) {
        let bad = |cause: &str| (INVALID, INVALID, cause.to_string(), false);
        let good = |key, val| (key, val, String::new(), true);

        let rtyp = self.common_under(orig, &mut |c, t, u| match c.ty(u) {
            // A channel must permit receive operations.
            Type::Chan { dir: ChanDir::Send, .. } => Some(format!("receive from send-only channel {}", c.ts(t))),
            _ => None,
        });
        let rtyp = match rtyp {
            Ok(t) => t,
            Err(cause) => return bad(&cause),
        };

        let int = BasicKind::Int.ty();
        let typ = self.array_ptr_deref(rtyp);
        match *self.ty(typ) {
            Type::Basic(kind, _) if kind.info() & IS_STRING != 0 => good(int, RUNE), // use 'rune' name
            Type::Basic(kind, _) if kind.info() & IS_INTEGER != 0 => {
                if self.allow_version(GO1_22) { good(orig, Ty::NIL) } else { bad("requires go1.22 or later") }
            }
            Type::Array { elem, .. } | Type::Slice(elem) => good(int, elem),
            Type::Map { key, elem } => good(key, elem),
            Type::Chan { elem, .. } => good(elem, Ty::NIL),
            Type::Signature(_) => {
                if !self.allow_version(GO1_23) {
                    return bad("requires go1.23 or later");
                }
                match self.iterator_key_val(typ) {
                    Ok((key, val)) => good(key, val),
                    Err(cause) => bad(&cause),
                }
            }
            _ => (Ty::NIL, Ty::NIL, String::new(), false),
        }
    }

    /// Key and value types (or NIL) of an iterator function with signature `sig`.
    fn iterator_key_val(&mut self, sig: Ty) -> Result<(Ty, Ty), String> {
        let bad = |what: &str| Err(format!("func must be func(yield func(...) bool): {what}"));

        // check iterator arity
        let s = self.sig(sig).clone();
        if s.params.len() != 1 {
            return bad("wrong argument count");
        }
        if !s.results.is_empty() {
            return bad("unexpected results");
        }

        // check iterator argument type
        let yield_type = self.obj_type(s.params[0]);
        let cb_type = match self.common_under(yield_type, &mut |_, _, _| None) {
            Ok(u) => u,
            Err(cause) => return bad(&format!("in yield type, {cause}")),
        };
        let cb = match self.ty(cb_type) {
            Type::Signature(s) => s.clone(),
            _ => return bad("argument is not func"),
        };
        if cb.params.len() > 2 {
            return bad("yield func has too many parameters");
        }
        // see go.dev/issues/71131, go.dev/issues/71164
        let result = if cb.results.len() == 1 { self.obj_type(cb.results[0]) } else { INVALID };
        if !self.identical(result, BasicKind::Bool.ty()) {
            if self.is_boolean(result) {
                return bad("yield func returns user-defined boolean, not bool");
            }
            return bad("yield func does not return bool");
        }
        if cb.variadic {
            return Err(format!("yield func of type {} cannot be variadic", self.ts(cb_type)));
        }

        // determine key and value types, if any
        let param = |i: usize| cb.params.get(i).map_or(Ty::NIL, |p| self.obj_type(*p));
        Ok((param(0), param(1)))
    }
}
