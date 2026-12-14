//! Port of types2/builtins.go: calls of built-in functions, including those
//! of package unsafe.

use crate::constant::{self as constant, Const, Kind};
use crate::expr::unparen;
use crate::types::*;
use crate::universe::PREDECLARED_FUNCS;
use crate::version::{GO1_17, GO1_20, GO1_21, GO1_26};
use dyigo_syntax::ast::*;

impl Checker {
    /// Type-checks a call of the built-in `id` and reports whether it is
    /// valid. Then `x` holds the result, except for `x.expr`, which is not set.
    pub fn builtin(&mut self, x: &mut Operand, call: E, id: BuiltinId) -> bool {
        // For len(x) and cap(x) we need to know if x contains any function
        // calls or receive operations.
        let saved = self.env.has_call_or_recv;
        let len_or_cap = matches!(id, BuiltinId::Len | BuiltinId::Cap);
        let ExprKind::Call { args, spread, .. } = &call.kind else { panic!("not a call") };
        if len_or_cap && !spread {
            self.env.has_call_or_recv = false;
        }
        let ok = self.builtin_call(x, call, args, *spread, id);
        if len_or_cap {
            self.env.has_call_or_recv = saved;
        }
        ok
    }

    fn builtin_call(&mut self, x: &mut Operand, call: E, arg_list: &'static [Expr], spread: bool, id: BuiltinId) -> bool {
        let ExprKind::Call { fun, .. } = &call.kind else { return false };
        let fun: E = fun;
        let bin = &PREDECLARED_FUNCS[id as usize];
        let all_args: Vec<E> = arg_list.iter().collect();

        // append is the only built-in that permits the use of ... for the last argument
        if spread && id != BuiltinId::Append {
            self.error(call.start(), format!("invalid operation: invalid use of ... with built-in {}", bin.name));
            self.use_(&all_args);
            return false;
        }

        // Evaluate arguments for built-ins that use ordinary (value) arguments.
        // The others evaluate them below.
        let mut args = vec![];
        let nargs;
        if matches!(id, BuiltinId::Make | BuiltinId::New | BuiltinId::Offsetof | BuiltinId::Trace) {
            nargs = arg_list.len();
        } else {
            args = self.expr_list(&all_args);
            nargs = args.len();
            if args.iter().any(|a| !a.is_valid()) {
                return false;
            }
            // first argument is always in x
            if let Some(a) = args.first() {
                *x = a.clone();
            }
        }

        // check argument count
        let msg = if nargs < bin.nargs {
            "not enough"
        } else if !bin.variadic && nargs > bin.nargs {
            "too many"
        } else {
            ""
        };
        if !msg.is_empty() {
            let msg = format!("invalid operation: {msg} arguments for {} (expected {}, found {nargs})", self.es(call), bin.nargs);
            self.error(call.start(), msg);
            return false;
        }

        let int = BasicKind::Int.ty();
        let uintptr = BasicKind::Uintptr.ty();
        let unsafe_pointer = BasicKind::UnsafePointer.ty();
        let string = BasicKind::String.ty();

        match id {
            BuiltinId::Append => {
                // append(s S, x ...E) S, where E is the element type of S
                // spec: "The variadic function append appends zero or more values x to
                // a slice s of type S and returns the resulting slice, also of type S.
                // As a special case, append also accepts a first argument assignable
                // to type []byte with a second argument of string type followed by ... ."

                // In either case, the first argument must be a slice; in particular it
                // cannot be the predeclared nil value (go.dev/issue/76220).
                let elem = match self.slice_elem(x) {
                    Ok(e) => e,
                    Err(cause) => {
                        self.error(x.pos(), format!("invalid append: {cause}"));
                        return false;
                    }
                };

                // Handle append(bytes, y...) special case, where
                // the type set of y is {string} or {string, []byte}.
                let sig;
                if nargs == 2 && spread && self.assignable_to_bytes(x) && self.bytes_or_string(args[1].typ) == Some(true) {
                    sig = self.make_sig(x.typ, &[x.typ, args[1].typ]);
                    self.sig_mut(sig).variadic = true;
                } else {
                    // Check arguments by creating a custom signature.
                    let rest = self.new_slice(elem); // []E required for variadic signature
                    sig = self.make_sig(x.typ, &[x.typ, rest]);
                    self.sig_mut(sig).variadic = true;
                    self.arguments(call, sig, &[], &[], &mut args, &mut vec![]);
                    // ok to continue even if there were errors: we know the result type
                }

                self.record_builtin_type(fun, sig);
                x.mode = Mode::Value;
                // x.typ is unchanged
            }

            BuiltinId::Cap | BuiltinId::Len => {
                let is_len = id == BuiltinId::Len;
                let mut mode = Mode::Invalid;
                let mut val = None;
                let u = self.underlying(x.typ);
                let t = self.array_ptr_deref(u);
                let is_param = self.is_type_param(x.typ);
                match *self.ty(t) {
                    Type::Basic(kind, _) if is_len && kind.info() & IS_STRING != 0 => {
                        mode = Mode::Value;
                        if let (Mode::Constant, Some(v)) = (x.mode, &x.val) {
                            mode = Mode::Constant;
                            val = Some(Const::int(constant::string_len(v)));
                        }
                    }
                    Type::Array { len, .. } => {
                        // spec: "The expressions len(s) and cap(s) are constants
                        // if the type of s is an array or pointer to an array and
                        // the expression s does not contain channel receives or
                        // function calls; in this case s is not evaluated."
                        mode = Mode::Value;
                        if !self.env.has_call_or_recv {
                            mode = Mode::Constant;
                            val = Some(if len >= 0 { Const::int(len) } else { Const::Unknown });
                        }
                    }
                    Type::Slice(_) | Type::Chan { .. } => mode = Mode::Value,
                    Type::Map { .. } if is_len => mode = Mode::Value,
                    Type::Interface(_) if is_param => {
                        let ok = self.under_is(x.typ, &mut |c, u| {
                            let t = c.array_ptr_deref(u);
                            match c.ty(t) {
                                Type::Basic(kind, _) => is_len && kind.info() & IS_STRING != 0,
                                Type::Array { .. } | Type::Slice(_) | Type::Chan { .. } => true,
                                Type::Map { .. } => is_len,
                                _ => false,
                            }
                        });
                        if ok {
                            mode = Mode::Value;
                        }
                    }
                    _ => {}
                }

                if mode == Mode::Invalid {
                    // avoid error if underlying type is invalid
                    if self.is_valid(u) {
                        self.error(x.pos(), format!("invalid argument: {} for built-in {}", self.os(x), bin.name));
                    }
                    return false;
                }

                // record the signature before changing x.typ
                if mode != Mode::Constant {
                    self.record_builtin_call(fun, int, &[x.typ]);
                }
                x.mode = mode;
                x.typ = int;
                x.val = val;
            }

            BuiltinId::Clear => {
                self.verify_version(fun.start(), GO1_21, "clear");
                let ok = self.under_is(x.typ, &mut |c, u| {
                    if matches!(c.ty(u), Type::Map { .. } | Type::Slice(_)) {
                        return true;
                    }
                    let msg = format!("invalid argument: cannot clear {}: argument must be (or constrained by) map or slice", c.os(x));
                    c.error(x.pos(), msg);
                    false
                });
                if !ok {
                    return false;
                }
                x.mode = Mode::NoValue;
                self.record_builtin_call(fun, Ty::NIL, &[x.typ]);
            }

            BuiltinId::Close => {
                let ok = self.under_is(x.typ, &mut |c, u| {
                    let what = match c.ty(u) {
                        Type::Chan { dir: ChanDir::Recv, .. } => "receive-only channel",
                        Type::Chan { .. } => return true,
                        _ => "non-channel",
                    };
                    c.error(x.pos(), format!("invalid operation: cannot close {what} {}", c.os(x)));
                    false
                });
                if !ok {
                    return false;
                }
                x.mode = Mode::NoValue;
                self.record_builtin_call(fun, Ty::NIL, &[x.typ]);
            }

            BuiltinId::Complex => {
                // complex(x, y floatT) complexT
                let y = &mut args[1];

                // convert or check untyped arguments
                match (self.is_untyped(x.typ), self.is_untyped(y.typ)) {
                    (false, false) => {} // nothing to do
                    (true, false) => self.convert_untyped(x, y.typ),
                    (false, true) => self.convert_untyped(y, x.typ),
                    (true, true) if x.mode == Mode::Constant && y.mode == Mode::Constant => {
                        // convert constants to untyped floating-point numbers if possible
                        for z in [&mut *x, &mut *y] {
                            let real = |v: &Const| constant::sign(&constant::imag(v)) == 0;
                            if self.is_numeric(z.typ) && z.val.as_ref().is_some_and(real) {
                                z.typ = BasicKind::UntypedFloat.ty();
                            }
                        }
                    }
                    (true, true) => {
                        // One contains a shift that is yet untyped. This will
                        // result in an error, because shifts of floats are not permitted.
                        self.convert_untyped(x, BasicKind::Float64.ty());
                        self.convert_untyped(y, BasicKind::Float64.ty());
                    }
                }
                if !x.is_valid() || !y.is_valid() {
                    return false;
                }

                // both argument types must be identical
                if !self.identical(x.typ, y.typ) {
                    let msg = format!("invalid operation: {} (mismatched types {} and {})", self.es(call), self.ts(x.typ), self.ts(y.typ));
                    self.error(x.pos(), msg);
                    return false;
                }

                // the argument types must be of floating-point type
                let res = self.apply_type_func(x, id, |kind| match kind {
                    BasicKind::Float32 => Some(BasicKind::Complex64),
                    BasicKind::Float64 => Some(BasicKind::Complex128),
                    BasicKind::UntypedFloat => Some(BasicKind::UntypedComplex),
                    _ => None,
                });
                let Some(res) = res else {
                    self.error(x.pos(), format!("invalid argument: arguments have type {}, expected floating-point", self.ts(x.typ)));
                    return false;
                };

                // if both arguments are constants, the result is a constant
                if let (Mode::Constant, Mode::Constant, Some(a), Some(b)) = (x.mode, y.mode, &x.val, &y.val) {
                    let im = constant::make_imag(&constant::to_float(b));
                    x.val = Some(constant::binary_op(&constant::to_float(a), BinOp::Add, &im));
                } else {
                    x.mode = Mode::Value;
                    self.record_builtin_call(fun, res, &[x.typ, x.typ]);
                }
                x.typ = res;
            }

            BuiltinId::Copy => {
                // copy(x, y []E) int
                // spec: "Both arguments must have identical element type E and must be
                // assignable to a slice of type []E. As a special case, copy also accepts
                // a destination argument assignable to type []byte with a source argument
                // of a string type."

                // In either case, the first argument must be a slice; in particular it
                // cannot be the predeclared nil value (go.dev/issue/79687).
                let dst = match self.slice_elem(x) {
                    Ok(e) => e,
                    Err(cause) => {
                        self.error(x.pos(), format!("invalid copy: {cause}"));
                        return false;
                    }
                };

                let y = &args[1];
                let special = self.assignable_to_bytes(x) && self.bytes_or_string(y.typ).is_some();
                if !special {
                    let src = match self.slice_elem(y) {
                        Ok(e) => e,
                        // If we have a string, for a better error message proceed with byte element type.
                        Err(_) if self.all_string(y.typ) => BYTE,
                        Err(cause) => {
                            self.error(y.pos(), format!("invalid copy: {cause}"));
                            return false;
                        }
                    };
                    if !self.identical(dst, src) {
                        let (x_str, y_str, dst, src) = (self.os(x), self.os(y), self.ts(dst), self.ts(src));
                        let msg = format!("invalid copy: arguments {x_str} and {y_str} have different element types {dst} and {src}");
                        self.error(x.pos(), msg);
                        return false;
                    }
                }

                self.record_builtin_call(fun, int, &[x.typ, y.typ]);
                x.mode = Mode::Value;
                x.typ = int;
            }

            BuiltinId::Delete => {
                // delete(map_, key)
                // map_ must be a map type or a type parameter describing map types.
                let map = x.typ;
                let mut key = Ty::NIL;
                let ok = self.under_is(map, &mut |c, u| {
                    let Type::Map { key: k, .. } = *c.ty(u) else {
                        c.error(x.pos(), format!("invalid argument: {} is not a map", c.os(x)));
                        return false;
                    };
                    if key.is_some() && !c.identical(k, key) {
                        c.error(x.pos(), format!("invalid argument: maps of {} must have identical key types", c.os(x)));
                        return false;
                    }
                    key = k;
                    true
                });
                if !ok {
                    return false;
                }

                *x = args[1].clone(); // key
                self.assignment(x, key, "argument to delete");
                if !x.is_valid() {
                    return false;
                }
                x.mode = Mode::NoValue;
                self.record_builtin_call(fun, Ty::NIL, &[map, key]);
            }

            BuiltinId::Imag | BuiltinId::Real => {
                // convert or check untyped argument
                if self.is_untyped(x.typ) {
                    if x.mode == Mode::Constant {
                        // An untyped constant number can always be considered
                        // as a complex constant.
                        if self.is_numeric(x.typ) {
                            x.typ = BasicKind::UntypedComplex.ty();
                        }
                    } else {
                        // It contains a (yet untyped non-constant) shift expression:
                        // the conversion will result in an error (shift of complex value).
                        self.convert_untyped(x, BasicKind::Complex128.ty());
                        if !x.is_valid() {
                            return false;
                        }
                    }
                }

                // the argument must be of complex type
                let res = self.apply_type_func(x, id, |kind| match kind {
                    BasicKind::Complex64 => Some(BasicKind::Float32),
                    BasicKind::Complex128 => Some(BasicKind::Float64),
                    BasicKind::UntypedComplex => Some(BasicKind::UntypedFloat),
                    _ => None,
                });
                let Some(res) = res else {
                    self.error(x.pos(), format!("invalid argument: argument has type {}, expected complex type", self.ts(x.typ)));
                    return false;
                };

                // if the argument is a constant, the result is a constant
                if x.mode == Mode::Constant {
                    let part = if id == BuiltinId::Real { constant::real } else { constant::imag };
                    x.val = x.val.as_ref().map(part);
                } else {
                    x.mode = Mode::Value;
                    self.record_builtin_call(fun, res, &[x.typ]);
                }
                x.typ = res;
            }

            BuiltinId::Make => {
                // make(T, n)
                // make(T, n, m)
                let arg0 = all_args[0];
                let t = self.var_type(arg0);
                if !self.is_valid(t) {
                    return false;
                }
                let u = self.common_under(t, &mut |c, _, u| match c.ty(u) {
                    Type::Slice(_) | Type::Map { .. } | Type::Chan { .. } => None,
                    Type::Nil => Some("no specific type".into()),
                    _ => Some("type must be slice, map, or channel".into()),
                });
                let min = match u {
                    Ok(u) if matches!(self.ty(u), Type::Slice(_)) => 2,
                    Ok(_) => 1,
                    Err(cause) => {
                        self.error(arg0.start(), format!("invalid argument: cannot make {}: {cause}", self.es(arg0)));
                        return false;
                    }
                };
                if nargs < min || min + 1 < nargs {
                    let msg = format!("invalid operation: {} expects {min} or {} arguments; found {nargs}", self.es(call), min + 1);
                    self.error(call.start(), msg);
                    return false;
                }

                let mut types = vec![t];
                let mut sizes = vec![]; // constant integer arguments, if any
                for arg in &all_args[1..] {
                    let (typ, size) = self.index(arg, -1); // ok to continue with an invalid type
                    types.push(typ);
                    if size >= 0 {
                        sizes.push(size);
                    }
                }
                if sizes.len() == 2 && sizes[0] > sizes[1] {
                    self.error(all_args[1].start(), "invalid argument: length and capacity swapped");
                    // safe to continue
                }
                x.mode = Mode::Value;
                x.typ = t;
                self.record_builtin_call(fun, t, &types);
            }

            BuiltinId::Max | BuiltinId::Min => {
                self.verify_version(fun.start(), GO1_21, &format!("built-in {}", bin.name));
                let op = if id == BuiltinId::Max { BinOp::Gt } else { BinOp::Lt };

                for (i, a) in args.iter_mut().enumerate() {
                    if !self.all_ordered(a.typ) {
                        self.error(a.pos(), format!("invalid argument: {} cannot be ordered", self.os(a)));
                        return false;
                    }

                    // The first argument is already in x and there's nothing left to do.
                    if i == 0 {
                        continue;
                    }
                    self.match_types(x, a);
                    if !x.is_valid() {
                        return false;
                    }
                    if !self.identical(x.typ, a.typ) {
                        let expr = a.expr.map_or(String::new(), |e| self.es(e));
                        let (xt, at) = (self.ts(x.typ), self.ts(a.typ));
                        let msg = format!("invalid argument: mismatched types {xt} (previous argument) and {at} (type of {expr})");
                        self.error(a.pos(), msg);
                        return false;
                    }
                    if let (Mode::Constant, Mode::Constant, Some(av), Some(xv)) = (a.mode, x.mode, &a.val, &x.val) {
                        if constant::compare(av, op, xv) {
                            *x = a.clone();
                        }
                    } else {
                        x.mode = Mode::Value;
                    }
                }

                // If nargs == 1, make sure x.mode is either a value or a constant.
                if x.mode != Mode::Constant {
                    x.mode = Mode::Value;
                    // A value must not be untyped.
                    self.assignment(x, self.empty_interface, &format!("argument to built-in {}", bin.name));
                    if !x.is_valid() {
                        return false;
                    }
                }

                // Use the final type computed above for all arguments.
                for a in &args {
                    if let Some(e) = a.expr {
                        self.update_expr_type(e, x.typ, true);
                    }
                }

                if x.mode != Mode::Constant {
                    self.record_builtin_call(fun, x.typ, &vec![x.typ; nargs]);
                }
            }

            BuiltinId::New => {
                // new(T) or new(expr)
                let arg = all_args[0];
                self.expr_or_type(x, arg, false);
                self.exclude(x, 1 << Mode::NoValue as usize | 1 << Mode::Builtin as usize);
                match x.mode {
                    Mode::Invalid => return false,
                    Mode::TypExpr => self.valid_var_type(arg, x.typ),
                    _ => {
                        if self.is_untyped(x.typ) {
                            // check for overflow and untyped nil
                            self.assignment(x, Ty::NIL, "argument to new");
                            if !x.is_valid() {
                                return false;
                            }
                        }
                        // report version error only if there are no other errors
                        self.verify_version(fun.start(), GO1_26, &format!("new({})", self.es(arg)));
                    }
                }

                let t = x.typ;
                x.mode = Mode::Value;
                x.typ = self.new_pointer(t);
                self.record_builtin_call(fun, x.typ, &[t]);
            }

            BuiltinId::Panic => {
                // record panic call if inside a function with result parameters
                // (for use in return.rs)
                if self.env.sig.is_some() && !self.sig(self.env.sig).results.is_empty() {
                    self.env.is_panic.insert(call.id);
                }

                self.assignment(x, self.empty_interface, "argument to panic");
                if !x.is_valid() {
                    return false;
                }
                x.mode = Mode::NoValue;
                self.record_builtin_call(fun, Ty::NIL, &[self.empty_interface]);
            }

            BuiltinId::Print | BuiltinId::Println => {
                let mut params = vec![];
                for a in &mut args {
                    self.assignment(a, Ty::NIL, &format!("argument to built-in {}", bin.name));
                    if !a.is_valid() {
                        return false;
                    }
                    params.push(a.typ);
                }
                x.mode = Mode::NoValue;
                self.record_builtin_call(fun, Ty::NIL, &params);
            }

            BuiltinId::Recover => {
                x.mode = Mode::Value;
                x.typ = self.empty_interface;
                self.record_builtin_call(fun, x.typ, &[]);
            }

            BuiltinId::Add => {
                // unsafe.Add(ptr unsafe.Pointer, len IntegerType) unsafe.Pointer
                self.verify_version(fun.start(), GO1_17, "unsafe.Add");
                self.assignment(x, unsafe_pointer, "argument to unsafe.Add");
                if !x.is_valid() {
                    return false;
                }
                let y = &mut args[1];
                if !self.is_valid_index(y, "length", true) {
                    return false;
                }
                x.mode = Mode::Value;
                x.typ = unsafe_pointer;
                self.record_builtin_call(fun, x.typ, &[x.typ, y.typ]);
            }

            BuiltinId::Alignof => {
                // unsafe.Alignof(x T) uintptr
                self.assignment(x, Ty::NIL, "argument to unsafe.Alignof");
                if !x.is_valid() {
                    return false;
                }
                if self.has_var_size(x.typ) {
                    x.mode = Mode::Value;
                    self.record_builtin_call(fun, uintptr, &[x.typ]);
                } else {
                    x.mode = Mode::Constant;
                    x.val = Some(Const::int(self.alignof(x.typ)));
                    // result is constant - no need to record signature
                }
                x.typ = uintptr;
            }

            BuiltinId::Offsetof => return self.offsetof_call(x, fun, all_args[0]),

            BuiltinId::Sizeof => {
                // unsafe.Sizeof(x T) uintptr
                self.assignment(x, Ty::NIL, "argument to unsafe.Sizeof");
                if !x.is_valid() {
                    return false;
                }
                if self.has_var_size(x.typ) {
                    x.mode = Mode::Value;
                    self.record_builtin_call(fun, uintptr, &[x.typ]);
                } else {
                    let size = self.sizeof(x.typ);
                    if size < 0 {
                        self.error(x.pos(), format!("{} is too large", self.os(x)));
                        return false;
                    }
                    x.mode = Mode::Constant;
                    x.val = Some(Const::int(size));
                    // result is constant - no need to record signature
                }
                x.typ = uintptr;
            }

            BuiltinId::Slice => {
                // unsafe.Slice(ptr *T, len IntegerType) []T
                self.verify_version(fun.start(), GO1_17, "unsafe.Slice");
                let ptr = self.common_under(x.typ, &mut |_, _, _| None).unwrap_or(Ty::NIL);
                let Type::Pointer(base) = *self.ty(ptr) else {
                    self.error(x.pos(), format!("invalid argument: {} is not a pointer", self.os(x)));
                    return false;
                };
                let y = &mut args[1];
                if !self.is_valid_index(y, "length", false) {
                    return false;
                }
                x.mode = Mode::Value;
                x.typ = self.new_slice(base);
                self.record_builtin_call(fun, x.typ, &[ptr, y.typ]);
            }

            BuiltinId::SliceData => {
                // unsafe.SliceData(slice []T) *T
                self.verify_version(fun.start(), GO1_20, "unsafe.SliceData");
                let slice = self.common_under(x.typ, &mut |_, _, _| None).unwrap_or(Ty::NIL);
                let Type::Slice(elem) = *self.ty(slice) else {
                    self.error(x.pos(), format!("invalid argument: {} is not a slice", self.os(x)));
                    return false;
                };
                x.mode = Mode::Value;
                x.typ = self.new_pointer(elem);
                self.record_builtin_call(fun, x.typ, &[slice]);
            }

            BuiltinId::String => {
                // unsafe.String(ptr *byte, len IntegerType) string
                self.verify_version(fun.start(), GO1_20, "unsafe.String");
                let ptr = self.new_pointer(BYTE);
                self.assignment(x, ptr, "argument to unsafe.String");
                if !x.is_valid() {
                    return false;
                }
                let y = &mut args[1];
                if !self.is_valid_index(y, "length", false) {
                    return false;
                }
                x.mode = Mode::Value;
                x.typ = string;
                self.record_builtin_call(fun, string, &[ptr, y.typ]);
            }

            BuiltinId::StringData => {
                // unsafe.StringData(str string) *byte
                self.verify_version(fun.start(), GO1_20, "unsafe.StringData");
                self.assignment(x, string, "argument to unsafe.StringData");
                if !x.is_valid() {
                    return false;
                }
                x.mode = Mode::Value;
                x.typ = self.new_pointer(BYTE);
                self.record_builtin_call(fun, x.typ, &[string]);
            }

            BuiltinId::Assert => {
                // assert(pred) causes an error if pred is false. The result is
                // the value of pred. Only available in self-test mode.
                if x.mode != Mode::Constant || !self.is_boolean(x.typ) {
                    self.error(x.pos(), format!("invalid argument: {} is not a boolean constant", self.os(x)));
                    return false;
                }
                let val = x.val.clone().unwrap_or(Const::Unknown);
                if val.kind() != Kind::Bool {
                    self.error(x.pos(), format!("internal error: value of {} should be a boolean constant", self.os(x)));
                    return false;
                }
                if !constant::bool_val(&val) {
                    self.error(call.start(), format!("{} failed", self.es(call)));
                    // compile-time assertion failure - safe to continue
                }
                // result is constant - no need to record signature
            }

            BuiltinId::Trace => {
                // The result of trace is the value of the first argument. Only
                // available in self-test mode. The output is omitted here.
                let Some((first, rest)) = all_args.split_first() else {
                    x.mode = Mode::NoValue;
                    return true;
                };
                self.raw_expr(None, x, first, Ty::NIL, false); // permit trace for types, e.g.: new(trace(T))
                for arg in rest {
                    self.raw_expr(None, &mut Operand::default(), arg, Ty::NIL, false);
                }
                return x.is_valid();
            }
        }

        true
    }

    /// unsafe.Offsetof(x T) uintptr, where x must be a selector
    fn offsetof_call(&mut self, x: &mut Operand, fun: E, arg0: E) -> bool {
        let selx = unparen(arg0);
        let ExprKind::Selector(operand, sel) = &selx.kind else {
            self.error(arg0.start(), format!("invalid argument: {} is not a selector expression", self.es(arg0)));
            self.use_(&[arg0]);
            return false;
        };
        self.expr(None, x, operand);
        if !x.is_valid() {
            return false;
        }

        let base = self.deref_struct_ptr(x.typ);
        let sel = &sel.name;
        let (obj, index, indirect) = self.lookup_field_or_method(base, false, self.pkg, sel, false);
        if obj.is_nil() {
            self.error(x.pos(), format!("invalid argument: {} has no single field {sel}", self.ts(base)));
            return false;
        }
        if self.is_func_obj(obj) {
            self.error(arg0.start(), format!("invalid argument: {} is a method value", self.es(arg0)));
            return false;
        }
        if indirect {
            self.error(x.pos(), format!("invalid argument: field {sel} is embedded via a pointer in {}", self.ts(base)));
            return false;
        }
        self.record_selection(selx, SelectionKind::FieldVal, base, obj, index.clone(), false);

        // record the selector expression (go.dev/issue/47895)
        let typ = self.obj_type(obj);
        let mode = if x.mode == Mode::Variable { Mode::Variable } else { Mode::Value };
        self.record(&mut Operand { mode, expr: Some(selx), typ, ..Operand::default() });

        // The field offset is considered a variable even if the field is
        // declared before the part of the struct which is variable-sized.
        if self.has_var_size(base) {
            x.mode = Mode::Value;
            self.record_builtin_call(fun, BasicKind::Uintptr.ty(), &[typ]);
        } else {
            let offs = self.offsetof(base, &index);
            if offs < 0 {
                self.error(x.pos(), format!("{} is too large", self.os(x)));
                return false;
            }
            x.mode = Mode::Constant;
            x.val = Some(Const::int(offs));
            // result is constant - no need to record signature
        }
        x.typ = BasicKind::Uintptr.ty();
        true
    }

    fn assignable_to_bytes(&mut self, x: &Operand) -> bool {
        let bytes = self.new_slice(BYTE);
        self.assignable_to(x, bytes, &mut String::new())
    }

    /// If the type set of `t` consists of []byte and string types only, says
    /// whether there is a string type.
    fn bytes_or_string(&mut self, t: Ty) -> Option<bool> {
        let mut has_string = false;
        for (_, u) in self.typeset(t) {
            match *self.ty(u) {
                Type::Slice(elem) => {
                    if !self.identical(elem, BYTE) {
                        return None;
                    }
                }
                Type::Basic(kind, _) if kind.info() & IS_STRING != 0 => has_string = true,
                _ => return None,
            }
        }
        Some(has_string)
    }

    /// The element type of slice `x`, or of all slices in its type set. The
    /// error says why there is none.
    pub fn slice_elem(&mut self, x: &Operand) -> Result<Ty, String> {
        let mut elem = Ty::NIL;
        for (_, u) in self.typeset(x.typ) {
            let Type::Slice(e) = *self.ty(u) else {
                // Printing a nil x would just print "nil".
                let have = if self.operand_is_nil(x) { "untyped nil".into() } else { self.os(x) };
                return Err(format!("argument must be a slice; have {have}"));
            };
            if elem.is_nil() {
                elem = e;
            } else if !self.identical(elem, e) {
                return Err(format!("mismatched slice element types {} and {} in {}", self.ts(elem), self.ts(e), self.os(x)));
            }
        }
        Ok(elem)
    }

    /// Is the size of `t` variable due to type parameters, or infinite due to a
    /// cycle that has not been checked yet?
    pub fn has_var_size(&mut self, t: Ty) -> bool {
        // Passing through the RHS of named types instead of using their
        // underlying types may give better error messages, and stores the
        // result in each of them.
        let t = self.unalias(t);
        match self.ty(t) {
            Type::Named(n) => {
                if n.has_var_size {
                    return n.var_size;
                }
                let obj = n.obj; // an instance has its own, positioned at the instantiation
                if let Some(&i) = self.obj_path_idx.get(&obj) {
                    let cycle = self.obj_path[i..].to_vec();
                    let start = self.first_in_src(&cycle);
                    self.cycle_error(&cycle, start);
                    return true;
                }

                self.push(obj);
                self.named_unpack(t);
                let rhs = self.named_rhs(t);
                let mut var_size = self.has_var_size(rhs);
                // Special case for portable simd types that rewrite to unknown sizes.
                let o = self.obj(obj);
                if o.pkg.is_some() && self.package(o.pkg).path == "simd" && *o.name == *"_simd" {
                    var_size = true;
                }
                let n = self.named_mut(t);
                if !n.has_var_size {
                    n.var_size = var_size;
                    n.has_var_size = true;
                }
                self.pop();
                var_size
            }
            // The array length is already computed. If it was a valid length, it
            // is constant; else, an error was reported in the computation.
            Type::Array { elem, .. } => self.has_var_size(*elem),
            Type::Struct { fields, .. } => {
                let fields = fields.clone();
                fields.iter().any(|f| self.has_var_size(self.obj_type(*f)))
            }
            Type::TypeParam(_) => true,
            _ => false,
        }
    }

    /// Applies `f` to the basic type of `x`. If `x` is of a type parameter
    /// type, the result is a new type parameter constrained by the results for
    /// the types in its type set. `None` if any application of `f` fails.
    fn apply_type_func(&mut self, x: &Operand, id: BuiltinId, f: fn(BasicKind) -> Option<BasicKind>) -> Option<Ty> {
        let apply = |c: &mut Checker, t: Ty| {
            let u = c.underlying(t);
            match c.ty(u) {
                Type::Basic(kind, _) => f(*kind).map(BasicKind::ty),
                _ => None,
            }
        };
        let tp = self.unalias(x.typ);
        let Type::TypeParam(crate::types::TypeParam { obj, index, .. }) = *self.ty(tp) else {
            return apply(self, x.typ);
        };

        // Test if the type set satisfies the requirements for the argument
        // type and collect possible result types at the same time.
        let iface = self.tparam_iface(tp);
        let tset = self.iface_type_set(iface);
        if !self.tset_has_terms(&tset) {
            return None;
        }
        let mut terms = vec![];
        for t in &tset.terms {
            terms.push(Term { tilde: t.tilde, typ: apply(self, t.typ)? });
        }

        // We can type-check this fine but we're introducing a synthetic type
        // parameter for the result. Report an error (see go.dev/issue/50912),
        // but continue type-checking.
        let msg = format!(
            "{} not supported as argument to built-in {} for go1.18 (see go.dev/issue/50937)",
            self.os(x), PREDECLARED_FUNCS[id as usize].name
        );
        self.soft_error(x.pos(), msg);

        let name = self.name(obj);
        let tpar = self.new_type_name(0, self.pkg, &name, Ty::NIL);
        let union = self.new_union(terms);
        let constraint = self.new_interface_type(&[], &[union]);
        let ptyp = self.new_type_param(tpar, constraint); // sets the type of tpar
        self.tparam_mut(ptyp).index = index;
        Some(ptyp)
    }

    /// Makes a signature for the given argument and result types. Default types
    /// are used for untyped arguments, and `res` may be NIL.
    pub fn make_sig(&mut self, res: Ty, args: &[Ty]) -> Ty {
        let mut params = vec![];
        for arg in args {
            let t = self.default_type(*arg);
            params.push(self.new_param(0, PkgId::NIL, "", t));
        }
        let mut results = vec![];
        if res.is_some() {
            results.push(self.new_var(VarKind::ResultVar, 0, PkgId::NIL, "", res));
        }
        self.new_signature(Signature { params: params.into(), results: results.into(), ..Signature::default() })
    }

    fn record_builtin_call(&mut self, fun: E, res: Ty, args: &[Ty]) {
        let sig = self.make_sig(res, args);
        self.record_builtin_type(fun, sig);
    }

    /// The array type A if `typ` is of the form *A; otherwise `typ`.
    pub fn array_ptr_deref(&mut self, typ: Ty) -> Ty {
        let t = self.unalias(typ);
        if let Type::Pointer(base) = *self.ty(t) {
            let a = self.underlying(base);
            if matches!(self.ty(a), Type::Array { .. }) {
                return a;
            }
        }
        typ
    }
}
