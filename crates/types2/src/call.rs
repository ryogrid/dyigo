//! Port of types2/call.go: calls, instantiations and selectors, and of
//! lookupError (errsupport.go).

use crate::assignments::operand_types;
use crate::check::{expr_name, refs, synthetic_expr, unparen};
use crate::errors::ErrorDesc;
use crate::store::is_exported;
use crate::subst::make_subst_map;
use crate::types::*;
use crate::typexpr::is_valid_name;
use crate::universe::PREDECLARED_FUNCS;
use crate::version::{GO1_18, GO1_21};
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;

/// `s` without its first character.
fn tail(s: &str) -> &str {
    let mut c = s.chars();
    c.next();
    c.as_str()
}

impl Checker {
    /// Instantiates the generic function `x`. Type arguments come from the index
    /// expression `inst` and from the assignment target `t`; at least one of
    /// them is given. Missing type arguments are inferred if `infer` is set.
    /// Otherwise, if there are too few, `x` is unchanged and the available
    /// ones are returned. The result is empty in all other cases.
    pub fn func_inst(&mut self, t: Option<&Target>, pos: Pos, x: &mut Operand, inst: Option<E>, infer: bool) -> Vec<Ty> {
        assert!(t.is_some() || inst.is_some());
        let inst_pos = inst.map_or(pos, |e| e.pos);
        if inst.is_some() {
            x.expr = inst;
        }
        let version_err = !self.verify_version(inst_pos, GO1_18, "function instantiation");

        let mut xlist = vec![];
        let mut targs = vec![];
        if let Some(Expr { kind: ExprKind::Index(_, args), .. }) = inst {
            xlist = refs(args);
            match self.type_list(&xlist) {
                Some(l) => targs = l,
                None => {
                    x.invalidate();
                    return vec![];
                }
            }
        }

        let sig = self.sig(x.typ).clone();
        let (got, want) = (targs.len(), sig.tparams.len());
        if got > want {
            self.error(xlist[got - 1].start(), format!("got {got} type arguments but want {want}"));
            x.invalidate();
            return vec![];
        }
        let xpos = x.expr.map_or(0, |e| e.pos);
        if got < want {
            if !infer {
                return targs;
            }
            // Treat the assignment `var tvar tsig = x` like a call g(tvar) of
            //     func g[type_parameters_of_x](func_type_of_x)
            let mut args = vec![];
            let mut params = vec![];
            let mut reverse = false;
            if let Some(t) = t {
                if !version_err && !self.allow_version(GO1_21) {
                    let how = if inst.is_some() { "partially" } else { "implicitly" };
                    self.version_error(inst_pos, GO1_21, &format!("{how} instantiated function in assignment"));
                }
                let gsig =
                    self.new_signature_type(ObjId::NIL, &[], &[], &sig.params, &sig.results, sig.variadic);
                params.push(self.new_param(xpos, self.pkg, "", gsig));
                // A pseudo-expression that makes sense in error messages of `infer`.
                let expr = synthetic_expr(xpos, ExprKind::Ident(t.desc.clone()));
                args.push(Operand { mode: Mode::Value, expr: Some(expr), typ: t.sig, ..Operand::default() });
                reverse = true;
            }
            // Renaming avoids problems with recursive instantiations.
            let params = self.new_tuple(&params);
            let (tparams, params) = self.rename_t_params(pos, &sig.tparams, params);
            let mut err = ErrorDesc::new();
            targs = self.infer(pos, &tparams, &targs, params, &mut args, reverse, &mut err);
            if targs.is_empty() {
                if !err.is_empty() {
                    self.report(err);
                }
                x.invalidate();
                return vec![];
            }
        }

        let expr = x.expr.expect("function without expression");
        x.typ = self.instantiate_signature(xpos, expr, x.typ, &targs, &xlist);
        x.mode = Mode::Value;
        vec![]
    }

    pub fn instantiate_signature(&mut self, pos: Pos, expr: E, typ: Ty, targs: &[Ty], xlist: &[E]) -> Ty {
        let tparams = self.sig(typ).tparams.clone();
        assert_eq!(targs.len(), tparams.len());
        let inst = self.instance(pos, typ, targs, Ty::NIL);
        self.record_instance(expr, targs, inst);

        // Type arguments are verified later (go.dev/issue/50450).
        let (targs, xlist) = (targs.to_vec(), xlist.to_vec());
        self.later(move |c| match c.verify(pos, &tparams, &targs) {
            (i, Err(err)) => {
                let pos = xlist.get(i as usize).map_or(pos, |e| e.start());
                c.soft_error(pos, err);
            }
            _ => c.mono_record_instance(pos, &tparams, &targs, &xlist),
        });
        inst
    }

    pub fn call_expr(&mut self, x: &mut Operand, call: E) -> ExprClass {
        let kind = self.call_expr1(x, call);
        x.expr = Some(call);
        kind
    }

    /// The caller sets `x.expr`.
    fn call_expr1(&mut self, x: &mut Operand, call: E) -> ExprClass {
        let ExprKind::Call { fun, args: arg_list, spread } = &call.kind else { unreachable!("not a call") };
        let fun: E = fun;
        let arg_list = refs(arg_list);
        let mut inst = None;
        if matches!(fun.kind, ExprKind::Index(..)) {
            if self.index_expr(x, fun) {
                // Delay the instantiation to argument checking, where type and
                // value arguments are combined for inference.
                assert!(x.mode == Mode::Value);
                inst = Some(fun);
            }
            x.expr = Some(fun);
            self.record(x);
        } else {
            self.expr_or_type(x, fun, true);
        }
        // x.typ may be generic

        match x.mode {
            Mode::Invalid => {
                self.use_(&arg_list);
                return ExprClass::Statement;
            }
            Mode::TypExpr => {
                self.non_generic(None, x);
                if x.is_valid() {
                    self.conversion_call(x, call, &arg_list, *spread);
                }
                return ExprClass::Conversion;
            }
            Mode::Builtin => {
                let id = x.id;
                if !self.builtin(x, call, id) {
                    x.invalidate();
                }
                // A non-constant result implies a function call.
                if x.is_valid() && x.mode != Mode::Constant {
                    self.env.has_call_or_recv = true;
                }
                return PREDECLARED_FUNCS[id as usize].kind;
            }
            _ => {}
        }

        // An ordinary function or method call; the signature may be generic.
        let cgocall = x.mode == Mode::CgoFunc;
        // All types in the type set of a type parameter must have the same
        // underlying signature.
        let common = self.common_under(x.typ, &mut |c, t, u| {
            let is_func = u.is_nil() || matches!(c.ty(u), Type::Signature(_));
            (!is_func).then(|| format!("{} is not a function", c.ts(t)))
        });
        let mut sig = match common {
            Ok(u) => u,
            Err(err) => {
                self.error(x.pos(), format!("invalid operation: cannot call {}: {err}", self.os(x)));
                x.invalidate();
                return ExprClass::Statement;
            }
        };
        let want = self.sig(sig).tparams.len();
        let was_generic = want > 0;

        // evaluate type arguments, if any
        let mut xlist = vec![];
        let mut targs = vec![];
        if let Some(inst @ Expr { kind: ExprKind::Index(_, list), .. }) = inst {
            xlist = refs(list);
            let Some(list) = self.type_list(&xlist) else {
                self.use_(&arg_list);
                x.invalidate();
                return ExprClass::Statement;
            };
            targs = list;
            let got = targs.len();
            if got > want {
                self.error(xlist[want].start(), format!("got {got} type arguments but want {want}"));
                self.use_(&arg_list);
                x.invalidate();
                return ExprClass::Statement;
            }
            // With all type arguments given, instantiate right away, so that the
            // type is recorded even if there are errors in the arguments.
            if got == want && want > 0 {
                self.verify_version(inst.start(), GO1_18, "function instantiation");
                sig = self.instantiate_signature(inst.pos, inst, sig, &targs, &xlist);
                targs.clear();
                xlist.clear();
            }
        }

        // evaluate arguments
        let (mut args, mut atargs) = self.generic_expr_list(&arg_list);
        let sig = self.arguments(call, sig, &targs, &xlist, &mut args, &mut atargs);
        let Signature { tparams, results, .. } = self.sig(sig).clone();
        if was_generic && tparams.is_empty() {
            // Update the recorded type to the instantiated one.
            self.record_type(fun, Mode::Value, sig);
        }

        // determine result
        match *results {
            [] => x.mode = Mode::NoValue,
            [res] => {
                let typ = self.obj_type(res);
                // There are no values of incomplete types.
                if !self.is_complete(typ) {
                    x.invalidate();
                    return ExprClass::Statement;
                }
                x.mode = if cgocall { Mode::CommaErr } else { Mode::Value };
                x.typ = typ;
            }
            _ => {
                x.mode = Mode::Value;
                x.typ = self.new_tuple(&results);
            }
        }
        self.env.has_call_or_recv = true;

        // If inference failed, operands must not have a parameterized type.
        if x.mode == Mode::Value && !tparams.is_empty() && self.is_parameterized(&tparams, x.typ) {
            x.invalidate();
        }
        ExprClass::Statement
    }

    /// Checks the conversion `x(args)`, where `x` is a type.
    fn conversion_call(&mut self, x: &mut Operand, call: E, args: &[E], spread: bool) {
        let t = x.typ;
        x.invalidate();
        if !self.is_complete(t) {
            return;
        }
        match *args {
            [] => self.error(call.start(), format!("missing argument in conversion to {}", self.ts(t))),
            [arg] => {
                let target = self.new_target(t, "conversion");
                self.expr(target.as_ref(), x, arg);
                if !x.is_valid() {
                    return;
                }
                let u = self.underlying(t);
                if matches!(self.ty(u), Type::Interface(_)) && !self.is_type_param(t) && !self.iface_is_method_set(u) {
                    let msg = format!(
                        "cannot use interface {} in conversion (contains specific type constraints or is comparable)",
                        self.ts(t)
                    );
                    self.error(call.start(), msg);
                } else if spread {
                    self.error(arg.start(), format!("invalid use of ... in conversion to {}", self.ts(t)));
                } else {
                    self.conversion(x, t);
                }
            }
            [.., last] => {
                self.use_(args);
                self.error(last.start(), format!("too many arguments in conversion to {}", self.ts(t)));
            }
        }
    }

    /// Evaluates a list of expressions. A single one may yield several operands.
    pub fn expr_list(&mut self, elist: &[E]) -> Vec<Operand> {
        if let [e] = *elist {
            return self.multi_expr(e, false).0;
        }
        let mut list = vec![];
        for &e in elist {
            let mut x = Operand::default();
            self.expr(None, &mut x, e);
            list.push(x);
        }
        list
    }

    /// Like `expr_list`, but since Go 1.21 operands may be generic functions
    /// that are not, or only partially, instantiated. The second result has
    /// the type arguments of the latter and is empty for all others.
    pub fn generic_expr_list(&mut self, elist: &[E]) -> (Vec<Operand>, Vec<Vec<Ty>>) {
        // Before Go 1.21, func_inst must infer missing type arguments.
        let infer = !self.allow_version(GO1_21);
        let (mut list, mut targs_list) = (vec![], vec![]);
        for &e in elist {
            let mut x = Operand::default();
            let mut targs = vec![];
            if matches!(e.kind, ExprKind::Index(..)) && self.index_expr(&mut x, e) {
                // x is a generic function
                let pos = x.expr.map_or(0, |e| e.pos);
                targs = self.func_inst(None, pos, &mut x, Some(e), infer);
                if targs.is_empty() {
                    // Instantiated, but not recorded by the usual evaluators.
                    self.record(&mut x);
                } else {
                    x.expr = Some(e);
                }
            } else if elist.len() > 1 {
                self.generic_expr(&mut x, e, Ty::NIL);
            } else {
                self.raw_expr(None, &mut x, e, Ty::NIL, true);
                self.exclude(&mut x, 1 << Mode::NoValue as usize | 1 << Mode::Builtin as usize | 1 << Mode::TypExpr as usize);
                if x.is_valid() && matches!(self.ty(x.typ), Type::Tuple(_)) {
                    // A call with several results.
                    let value = |v: &ObjId| Operand { mode: Mode::Value, expr: Some(e), typ: self.obj_type(*v), ..Operand::default() };
                    return (self.tuple(x.typ).iter().map(value).collect(), vec![]);
                }
            }
            list.push(x);
            targs_list.push(targs);
        }
        (list, targs_list)
    }

    /// Checks the arguments of a call of `sig`, all of which may be generic.
    /// `targs` (with expressions `xlist`) are the type arguments given for the
    /// callee, `atargs[i]` those for `args[i]`. All missing type arguments are
    /// inferred together. Returns the instantiated signature, or `sig` after an error.
    pub fn arguments(
        &mut self, call: E, sig: Ty, targs: &[Ty], xlist: &[E], args: &mut Vec<Operand>, atargs: &mut Vec<Vec<Ty>>,
    ) -> Ty {
        let ExprKind::Call { fun, args: arg_list, spread } = &call.kind else { unreachable!("not a call") };
        let ddd = *spread;
        let s = self.sig(sig).clone();
        let mut rsig = sig;
        let nargs = args.len();
        let mut npars = s.params.len();

        // Parameters, adjusted for calls of variadic functions without `...`.
        let mut sig_params = s.params.clone();
        let mut adjusted = false;
        if s.variadic {
            if ddd {
                if arg_list.len() == 1 && nargs > 1 {
                    // f(g()...) where g has several results
                    self.error(call.start(), format!("cannot use ... with {nargs}-valued {}", self.es(&arg_list[0])));
                    return rsig;
                }
            } else if nargs + 1 >= npars {
                // One parameter for each argument that is passed in the slice.
                let mut vars = s.params[..npars - 1].to_vec();
                let last = self.obj(s.params[npars - 1]).clone();
                let Type::Slice(elem) = *self.ty(last.typ) else { panic!("variadic parameter is not a slice") };
                while vars.len() < nargs {
                    vars.push(self.new_param(last.pos, last.pkg, &last.name, elem));
                }
                sig_params = vars.into();
                adjusted = true;
                npars = nargs;
            } else {
                npars -= 1; // for the error message below
            }
        } else if ddd {
            self.error(call.start(), format!("cannot use ... in call to non-variadic {}", self.es(fun)));
            return rsig;
        }

        // check argument count
        if nargs != npars {
            let (at, qualifier) = if nargs > npars {
                (args[npars].pos(), "too many") // at the first extra argument
            } else {
                (args.last().map_or(call.start(), |a| a.pos()), "not enough")
            };
            let mut err = ErrorDesc::new();
            err.addf(at, format!("{qualifier} arguments in call to {}", self.es(fun)));
            err.addf(0, format!("have {}", self.types_summary(&operand_types(args), false, ddd)));
            err.addf(0, format!("want {}", self.types_summary(&self.var_types(&s.params), s.variadic, false)));
            self.report(err);
            return rsig;
        }

        // Collect the type parameters of the callee. They are renamed to avoid
        // problems with recursive calls.
        let mut tparams = vec![];
        let mut targs = targs.to_vec();
        let n = s.tparams.len();
        if n > 0 {
            if !self.allow_version(GO1_18) {
                let what = match fun.kind {
                    ExprKind::Index(..) => "function instantiation",
                    _ => "implicit function instantiation",
                };
                self.version_error(call.start(), GO1_18, what);
            }
            let params = self.new_tuple(&sig_params);
            let (tp, params) = self.rename_t_params(call.pos, &s.tparams, params);
            tparams = tp;
            sig_params = self.tuple(params);
            targs.resize(tparams.len(), Ty::NIL);
        }
        assert_eq!(tparams.len(), targs.len());

        // Add those of generic function arguments.
        let mut generic_args = vec![];
        for (i, arg) in args.iter_mut().enumerate() {
            let asig = match self.ty(arg.typ) {
                Type::Signature(a) if !a.tparams.is_empty() => a.clone(),
                _ => continue,
            };
            // Work on a copy, since the type is also that of the function object
            // (go.dev/issues/63260). Each argument gets its own type parameters,
            // for cases like f(g, g) (go.dev/issues/59956).
            let atparams = asig.tparams.clone();
            let copy = self.new_signature(asig);
            let (atparams, t) = self.rename_t_params(call.pos, &atparams, copy);
            self.sig_mut(t).tparams = atparams.as_slice().into();
            arg.typ = t;
            tparams.extend(atparams);
            if let Some(a) = atargs.get(i) {
                targs.extend(a);
            }
            targs.resize(tparams.len(), Ty::NIL);
            generic_args.push(i);
        }
        if let Some(&i) = generic_args.first() {
            self.verify_version(args[i].pos(), GO1_21, "implicitly instantiated function as argument");
        }

        // Infer the missing type arguments of callee and arguments.
        if !tparams.is_empty() {
            let mut err = ErrorDesc::new();
            let params = self.new_tuple(&sig_params);
            targs = self.infer(call.pos, &tparams, &targs, params, args, false, &mut err);
            if targs.is_empty() {
                if !err.is_empty() {
                    let msg = format!("in call to {}, {}", self.es(fun), self.error_msg(&err));
                    self.error(err.pos(), msg);
                }
                return rsig;
            }
            if n > 0 {
                rsig = self.instantiate_signature(call.pos, fun, sig, &targs[..n], xlist);
                // Adjusted parameters must be instantiated separately.
                sig_params = if adjusted {
                    let smap = make_subst_map(&tparams[..n], &targs[..n]);
                    let t = self.subst(call.pos, params, &smap, Ty::NIL);
                    self.tuple(t)
                } else {
                    self.sig(rsig).params.clone()
                };
            }
            let mut j = n;
            for i in generic_args {
                let arg = &mut args[i];
                let k = j + self.sig(arg.typ).tparams.len();
                let expr = arg.expr.expect("argument without expression");
                arg.typ = self.instantiate_signature(call.pos, expr, arg.typ, &targs[j..k], &[]);
                self.record(arg); // not done by the usual evaluators
                j = k;
            }
        }

        // check arguments
        if !args.is_empty() {
            let context = format!("argument to {}", self.es(fun));
            for (a, &p) in args.iter_mut().zip(sig_params.iter()) {
                self.assignment(a, self.obj_type(p), &context);
            }
        }
        rsig
    }

    /// `error_.msg`: all parts of an error except for its position.
    fn error_msg(&self, err: &ErrorDesc) -> String {
        let mut s = String::new();
        for (i, (pos, msg)) in err.desc.iter().enumerate() {
            if i > 0 {
                s.push_str("\n\t");
                if *pos != 0 {
                    s.push_str(&format!("{}: ", self.pos_string(*pos)));
                }
            }
            s.push_str(msg);
        }
        s
    }

    /// Sets `x` to the selected entity, or invalidates it. A type is expected
    /// if `want_type` is set.
    pub fn selector(&mut self, x: &mut Operand, e: E, want_type: bool) {
        if !self.selector1(x, e, want_type) {
            x.invalidate();
            x.typ = INVALID;
        }
        x.expr = Some(e);
    }

    fn selector1(&mut self, x: &mut Operand, e: E, want_type: bool) -> bool {
        let ExprKind::Selector(base, sel_ident) = &e.kind else { unreachable!("not a selector") };
        let sel = sel_ident.name.as_str();
        let sel_pos = sel_ident.pos;

        // Package names only appear in qualified identifiers, handled here.
        if let Some(name) = expr_name(base) {
            let pname = self.lookup(name);
            if let ObjKind::PkgName { imported } = self.obj(pname).kind {
                self.record_use_at(base.pos, pname);
                self.used_pkg_names.insert(pname);
                return self.qualified_ident(x, e, sel_ident, imported);
            }
        }

        self.expr_or_type(x, base, false);
        match x.mode {
            Mode::Builtin => {
                self.error(e.pos, format!("invalid use of {} in selector expression", self.os(x)));
                return false;
            }
            Mode::Invalid => return false,
            _ => {}
        }
        // Nothing can be selected from incomplete types.
        if !self.is_complete(x.typ) {
            return false;
        }
        // Below are only values. Checked here, because invalid method
        // declarations would lead to crashes (go.dev/issue/57522).
        if want_type {
            self.error(sel_pos, format!("{} is not a type", self.es(e)));
            return false;
        }
        // Pointers are dereferenced implicitly.
        let under = self.underlying(x.typ);
        if let Type::Pointer(base) = *self.ty(under) {
            if !self.is_complete(base) {
                return false;
            }
        }

        let addressable = x.mode == Mode::Variable;
        let (obj, index, indirect) = self.lookup_field_or_method(x.typ, addressable, self.pkg, sel, false);
        if obj.is_nil() {
            if !self.is_valid(under) {
                return false; // reported before (go.dev/issue/49541)
            }
            let typ = self.ts(x.typ);
            let expr = x.expr.map_or(String::new(), |e| self.es(e));
            let msg = if !index.is_empty() {
                format!("ambiguous selector {expr}.{sel}")
            } else if indirect && x.mode == Mode::TypExpr {
                format!("invalid method expression {typ}.{sel} (needs pointer receiver (*{typ}).{sel})")
            } else if indirect {
                format!("cannot call pointer method {sel} on {typ}")
            } else {
                let why = if self.is_interface_ptr(x.typ) {
                    self.interface_ptr_error(x.typ)
                } else {
                    let (alt, _, _) = self.lookup_field_or_method(x.typ, addressable, self.pkg, sel, true);
                    self.lookup_error(x.typ, sel, alt, false)
                };
                format!("{expr}.{sel} undefined ({why})")
            };
            self.error(sel_pos, msg);
            return false;
        }

        if self.is_var(obj) {
            if x.mode == Mode::TypExpr {
                let msg = format!("operand for field selector {sel} must be value of type {}", self.ts(x.typ));
                self.error(base.start(), msg);
                return false;
            }
            self.record_selection(e, SelectionKind::FieldVal, x.typ, obj, index, indirect);
            x.mode = if addressable || indirect { Mode::Variable } else { Mode::Value };
            x.typ = self.obj_type(obj);
            return true;
        }

        assert!(self.is_func_obj(obj));
        self.obj_decl(obj); // ensure a fully set-up signature
        self.add_decl_dep(obj);
        let mut sig = self.sig(self.obj_type(obj)).clone();
        if x.mode == Mode::TypExpr {
            self.record_selection(e, SelectionKind::MethodExpr, x.typ, obj, index, indirect);
            if sig.recv.is_nil() {
                self.error(e.start(), "illegal cycle in method declaration");
                return false;
            }
            // The receiver becomes the first parameter. It has a name if the
            // others do, which matters for error messages.
            let recv = self.obj(sig.recv).clone();
            let name: &str = match sig.params.first() {
                Some(p) if !self.obj(*p).name.is_empty() => if recv.name.is_empty() { "_" } else { &recv.name },
                _ => "",
            };
            let mut params = vec![self.new_param(recv.pos, recv.pkg, name, x.typ)];
            params.extend(sig.params.iter());
            x.typ = self.new_signature(Signature {
                tparams: sig.tparams, recvold: RecvOld::FirstParam, params: params.into(), results: sig.results,
                variadic: sig.variadic, ..Signature::default()
            });
        } else {
            self.record_selection(e, SelectionKind::MethodVal, x.typ, obj, index, indirect);
            sig.recvold = RecvOld::Recv(sig.recv);
            sig.recv = ObjId::NIL;
            x.typ = self.new_signature(sig);
        }
        x.mode = Mode::Value;
        true
    }

    /// Sets `x` to the object `sel` of package `pkg`.
    fn qualified_ident(&mut self, x: &mut Operand, e: E, sel: &'static Ident, pkg: PkgId) -> bool {
        let name = sel.name.as_str();
        let scope = self.package(pkg).scope;
        let exp = self.scope_lookup(scope, name);
        // The oracle's export data has an unexported object only if an exported
        // declaration or inlinable function refers to it; others are undefined.
        // That hardly ever applies to the internals of the runtime.
        let hidden = exp.is_some() && !self.is_exported_obj(exp);
        if exp.is_nil() || (hidden && self.package(pkg).path == "runtime") {
            if !self.package(pkg).fake && is_valid_name(name) {
                // Suggest a name that differs only in case.
                let but = match self.scope_lookup_ignoring_case(scope, name, true).first() {
                    Some(o) => format!(" (but have {})", self.obj(*o).name),
                    None => String::new(),
                };
                self.error(sel.pos, format!("undefined: {}{but}", self.es(e)));
            }
            return false;
        }
        if hidden {
            self.error(sel.pos, format!("name {name} not exported by package {}", self.package(pkg).name));
            // ok to continue
        }
        self.record_use(sel, exp);

        // Imported objects are always fully set up.
        let obj = self.obj(exp);
        x.typ = obj.typ;
        x.mode = match &obj.kind {
            ObjKind::Const { val } => {
                x.val = val.clone();
                Mode::Constant
            }
            ObjKind::TypeName => Mode::TypExpr,
            ObjKind::Var { .. } => Mode::Variable,
            ObjKind::Func { .. } => Mode::Value,
            ObjKind::Builtin(id) => {
                x.id = *id;
                Mode::Builtin
            }
            k => unreachable!("unexpected object {k:?}"),
        };
        true
    }

    /// Explains why `sel` was not found in `typ`. `obj` is what a lookup
    /// ignoring case found, or NIL. `struct_lit` selects the wording for keys of
    /// struct literals.
    pub fn lookup_error(&self, typ: Ty, sel: &str, obj: ObjId, struct_lit: bool) -> String {
        #[derive(PartialEq)]
        enum Case { Missing, Misspelled, Unexported, Inaccessible }
        let alt = &*self.obj(obj).name;
        let same_tail = tail(sel) == tail(alt);
        let e = if obj.is_nil() {
            Case::Missing
        } else if self.obj(obj).pkg == self.pkg {
            Case::Misspelled
        } else {
            match (is_exported(sel), is_exported(alt)) {
                (true, true) => Case::Misspelled,
                (true, false) if same_tail => Case::Unexported,
                (false, true) if same_tail => Case::Misspelled,
                (false, false) if sel == alt => Case::Inaccessible,
                _ => Case::Missing,
            }
        };

        let typ = self.ts(typ);
        if struct_lit {
            let unknown = format!("unknown field {sel} in struct literal of type {typ}");
            return match e {
                Case::Missing => unknown,
                Case::Misspelled => format!("{unknown}, but does have {alt}"),
                Case::Unexported => format!("{unknown}, but does have unexported {alt}"),
                Case::Inaccessible => format!("cannot refer to unexported field {alt} in struct literal of type {typ}"),
            };
        }
        let what = match self.obj(obj).kind {
            ObjKind::Var { .. } => "field",
            ObjKind::Func { .. } => "method",
            _ => "object",
        };
        let missing = format!("type {typ} has no field or method {sel}");
        match e {
            Case::Missing => missing,
            Case::Misspelled => format!("{missing}, but does have {what} {alt}"),
            Case::Unexported => format!("{missing}, but does have unexported {what} {alt}"),
            Case::Inaccessible => format!("cannot refer to unexported {what} {alt}"),
        }
    }

    /// Evaluates expressions after another error, so that variables count as
    /// used. Returns whether there were no errors in them.
    pub fn use_(&mut self, args: &[E]) -> bool {
        self.use_n(args, false)
    }
    /// Like `use_`, for the left side of an assignment: variables do not count as used.
    pub fn use_lhs(&mut self, args: &[E]) -> bool {
        self.use_n(args, true)
    }
    fn use_n(&mut self, args: &[E], lhs: bool) -> bool {
        let mut ok = true;
        for &e in args {
            ok &= self.use1(e, lhs);
        }
        ok
    }
    fn use1(&mut self, e: E, lhs: bool) -> bool {
        let mut x = Operand::default();
        let n = unparen(e);
        match expr_name(n) {
            Some("_") => return true, // no error for blank
            Some(name) => {
                let v = if lhs { self.lhs_use(name) } else { None };
                self.expr_or_type(&mut x, n, true);
                self.restore_use(v);
            }
            None => {
                self.raw_expr(None, &mut x, e, Ty::NIL, true);
            }
        }
        x.is_valid()
    }
}
