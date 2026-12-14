//! Port of types2/infer.go: type parameter inference.

use crate::errors::ErrorDesc;
use crate::subst::{make_subst_map, SubstMap};
use crate::types::*;
use crate::unify::{Unifier, ASSIGN, EXACT, INEXACT};
use crate::version::GO1_21;
use dyigo_syntax::Pos;
use dyigo_syntax::hash::{HashMap, HashSet};

impl Checker {
    /// Infers the type arguments missing in `targs` (which may be shorter than
    /// `tparams` and contain NIL) from the function arguments `args` for the
    /// parameter tuple `params`. Returns an empty list on failure; errors are
    /// added to `err`, except for invalid arguments. `reverse` inverts the
    /// wording for reverse inference, where the call is synthetic.
    pub fn infer(&mut self, pos: Pos, tparams: &[Ty], targs: &[Ty], params: Ty, args: &mut Vec<Operand>, reverse: bool, err: &mut ErrorDesc) -> Vec<Ty> {
        let n = tparams.len();
        assert!(n > 0 && targs.len() <= n);
        let mut params = self.tuple(params);
        assert_eq!(params.len(), args.len());

        if targs.len() == n && targs.iter().all(|t| t.is_some()) {
            return targs.to_vec();
        }
        // Avoid follow-on errors (go.dev/issue/60434).
        if args.iter().any(|a| !a.is_valid()) {
            return vec![];
        }
        let mut targs = targs.to_vec();
        targs.resize(n, Ty::NIL);

        // Substitute the given type arguments. Matching parameters that already
        // have one might fail, since it uses type identity rather than
        // assignability. This also gives better error messages.
        if !params.is_empty() {
            params = self.subst_vars(0, &params, &make_subst_map(tparams, &targs));
        }

        // --- 1: function arguments
        let mut u = Unifier::new(tparams, &targs, self.allow_version(GO1_21));
        // Indices of generic parameters with untyped arguments.
        let mut untyped = vec![];
        for (i, arg) in args.iter().enumerate() {
            let par = self.obj_type(params[i]);
            if !self.is_parameterized(tparams, par) && !self.is_parameterized(tparams, arg.typ) {
                continue;
            }
            if self.is_typed(arg.typ) {
                if !u.unify(self, par, arg.typ, ASSIGN) {
                    self.infer_mismatch(&u, tparams, par, arg, reverse, err);
                    return vec![];
                }
            } else if matches!(self.ty(par), Type::TypeParam(_)) && !self.operand_is_nil(arg) {
                // Default types are basic, so an untyped argument can only match
                // a type parameter. Untyped nil has no default type.
                untyped.push(i);
            }
        }

        // --- 2: constraints, as long as there is progress
        loop {
            let unknowns = u.unknowns();
            for tpar in tparams {
                let tx = u.at(*tpar);
                let (core, single) = self.core_term(*tpar);
                if let Some(core) = core {
                    if tx.is_some() {
                        // With a tilde the core type is an underlying type, and
                        // unification looks under defined types by itself.
                        if !u.unify(self, tx, core.typ, INEXACT) {
                            let bound = self.tparam(*tpar).bound;
                            err.addf(pos, format!("{} (type {}) does not satisfy {}", self.ts(*tpar), self.ts(tx), self.ts(bound)));
                            return vec![];
                        }
                    } else if single && !core.tilde {
                        u.set(*tpar, core.typ); // the only possible type
                    }
                }
                // A known type must have the methods of the constraint, which
                // may provide more type arguments. If it still depends on type
                // parameters, its method set is unknown.
                if tx.is_some() && !self.is_parameterized(tparams, tx) {
                    let constraint = self.tparam_iface(*tpar);
                    let mut cause = String::new();
                    if !self.has_all_methods(tx, constraint, true, &mut |c, x, y| u.unify(c, x, y, EXACT), &mut cause) {
                        let bound = self.tparam(*tpar).bound;
                        err.addf(pos, format!("{} (type {}) does not satisfy {} {cause}", self.ts(*tpar), self.ts(tx), self.ts(bound)));
                        return vec![];
                    }
                }
            }
            if u.unknowns() == unknowns {
                break;
            }
        }

        // --- 3: untyped constants
        // The largest untyped type for each type parameter that is still unknown.
        let mut max_untyped: Vec<(Ty, Ty)> = vec![];
        for i in untyped {
            let tpar = self.obj_type(params[i]);
            if u.at(tpar).is_some() {
                continue;
            }
            let arg = &args[i];
            match max_untyped.iter_mut().find(|m| m.0 == tpar) {
                None => max_untyped.push((tpar, arg.typ)),
                Some((_, max)) => {
                    let m = self.max_type(*max, arg.typ);
                    if m.is_nil() {
                        err.addf(
                            arg.pos(),
                            format!("mismatched types {} and {} (cannot infer {})", self.ts(*max), self.ts(arg.typ), self.ts(tpar)),
                        );
                        return vec![];
                    }
                    *max = m;
                }
            }
        }
        for (tpar, typ) in max_untyped {
            u.set(tpar, self.default_type(typ));
        }

        // --- simplify
        // The inferred types may refer to type parameters of the list, e.g.
        // [int, []C, *A] for [A any, B interface{ []C }, C interface{ *A }].
        // Substitute until nothing changes, having removed cycles.
        let mut inferred = u.inferred(tparams);
        self.kill_cycles(tparams, &mut inferred);
        let mut dirty: Vec<usize> = (0..n).filter(|i| inferred[*i].is_some() && targs[*i].is_nil()).collect();
        while !dirty.is_empty() {
            let smap = make_subst_map(tparams, &inferred);
            dirty.retain(|i| {
                let t0 = inferred[*i];
                let t1 = self.subst(0, t0, &smap, Ty::NIL);
                if t1 == t0 {
                    return false;
                }
                // A generic function argument is not generic anymore if all its
                // type parameters were replaced (go.dev/issue/59953).
                if matches!(self.ty(t1), Type::Signature(s) if !s.tparams.is_empty()) && !self.is_parameterized(tparams, t1) {
                    self.sig_mut(t1).tparams = no_types();
                }
                inferred[*i] = t1;
                true
            });
        }

        // Type parameters may be left over (go.dev/issue/45548).
        for (i, typ) in inferred.iter().enumerate() {
            if typ.is_nil() || self.is_parameterized(tparams, *typ) {
                let o = self.obj(self.tparam(tparams[i]).obj);
                let (name, pos1) = (o.name.clone(), o.pos);
                let decl = self.source.borrow().position(pos1);
                err.addf(pos, format!("cannot infer {name} (declared at {decl})"));
                return vec![];
            }
        }
        inferred
    }
    /// Reports that the type of `arg` does not match parameter type `tpar`.
    fn infer_mismatch(&mut self, u: &Unifier, tparams: &[Ty], tpar: Ty, arg: &Operand, reverse: bool, err: &mut ErrorDesc) {
        let (pos, targ) = (arg.pos(), self.ts(arg.typ));
        let expr = arg.expr.map_or(String::new(), |e| self.es(e));
        let par = self.ts(tpar);
        let targs = u.inferred(tparams);
        if targs.iter().all(|t| t.is_nil()) {
            let list = self.type_params_string(tparams);
            return err.addf(pos, format!("type {targ} of {expr} does not match {par} (cannot infer {list})"));
        }
        let inferred = self.subst(pos, tpar, &make_subst_map(tparams, &targs), Ty::NIL);
        if inferred == tpar {
            return err.addf(pos, format!("type {targ} of {expr} does not match {par}"));
        }
        let inferred = self.ts(inferred);
        err.addf(
            pos,
            if reverse {
                format!("inferred type {inferred} for {par} does not match type {targ} of {expr}")
            } else {
                format!("type {targ} of {expr} does not match inferred type {inferred} for {par}")
            },
        );
    }

    /// Gives the type parameters in `typ` a new identity, and returns the new
    /// ones with the updated type. In a recursive call f(x) within f[P], the P
    /// of the argument would otherwise be confused with the P to be inferred.
    /// Type parameters held by a generic function `typ` itself are not changed.
    pub fn rename_t_params(&mut self, pos: Pos, tparams: &[Ty], typ: Ty) -> (Vec<Ty>, Ty) {
        if tparams.is_empty() {
            return (vec![], typ);
        }
        let tparams2: Vec<Ty> = tparams.iter().map(|t| self.clone_type_param(*t, false)).collect();
        let map: SubstMap = make_subst_map(tparams, &tparams2);
        for (t, t2) in tparams.iter().zip(&tparams2) {
            let bound = self.subst(pos, self.tparam(*t).bound, &map, Ty::NIL);
            self.tparam_mut(*t2).bound = bound;
        }
        let typ = self.subst(pos, typ, &map, Ty::NIL);
        (tparams2, typ)
    }
    /// The names of type parameters: "P", "P and Q", "P, Q, and R".
    pub fn type_params_string(&self, list: &[Ty]) -> String {
        let names: Vec<_> = list.iter().map(|t| self.name(self.tparam(*t).obj)).collect();
        match &names[..] {
            [] => String::new(),
            [a] => a.to_string(),
            [a, b] => format!("{a} and {b}"),
            [init @ .., last] => format!("{}, and {last}", init.join(", ")),
        }
    }

    /// Does `typ` contain any of `tparams`? Only parameters and results of a
    /// generic function are considered, not its type parameter list.
    pub fn is_parameterized(&mut self, tparams: &[Ty], typ: Ty) -> bool {
        self.is_parameterized1(tparams, typ, &mut HashMap::default())
    }
    fn is_parameterized1(&mut self, tparams: &[Ty], typ: Ty, seen: &mut HashMap<Ty, bool>) -> bool {
        if let Some(r) = seen.get(&typ) {
            return *r;
        }
        seen.insert(typ, false);
        let r = match self.ty(typ) {
            Type::Nil | Type::Basic(..) | Type::Union(_) => false,
            Type::Alias(_) => {
                let t = self.unalias(typ);
                self.is_parameterized1(tparams, t, seen)
            }
            Type::Array { elem, .. } | Type::Slice(elem) | Type::Pointer(elem) | Type::Chan { elem, .. } => {
                self.is_parameterized1(tparams, *elem, seen)
            }
            Type::Map { key, elem } => {
                let (key, elem) = (*key, *elem);
                self.is_parameterized1(tparams, key, seen) || self.is_parameterized1(tparams, elem, seen)
            }
            Type::Struct { fields: vars, .. } | Type::Tuple(vars) => {
                let vars = vars.clone();
                self.any_parameterized(tparams, &vars, seen)
            }
            Type::Signature(s) => {
                let (params, results) = (s.params.clone(), s.results.clone());
                self.any_parameterized(tparams, &params, seen) || self.any_parameterized(tparams, &results, seen)
            }
            Type::Interface(_) => {
                let s = self.iface_type_set(typ);
                self.any_parameterized(tparams, &s.methods, seen)
                    || s.has_terms() && s.terms.iter().all(|t| self.is_parameterized1(tparams, t.typ, seen))
            }
            Type::Named(_) => self.named_type_args(typ).iter().any(|t| self.is_parameterized1(tparams, *t, seen)),
            Type::TypeParam(_) => tparams.contains(&typ),
        };
        seen.insert(typ, r);
        r
    }
    fn any_parameterized(&mut self, tparams: &[Ty], list: &[ObjId], seen: &mut HashMap<Ty, bool>) -> bool {
        list.iter().any(|o| self.is_parameterized1(tparams, self.obj_type(*o), seen))
    }

    /// The single specific type of `tpar` with `true`, or else its core type with
    /// `false`; with a tilde if any term has one.
    pub fn core_term(&mut self, tpar: Ty) -> (Option<Term>, bool) {
        let terms = self.tparam_terms(tpar);
        if let [single] = terms[..] {
            return (Some(single), true);
        }
        let typ = self.core_type(tpar);
        let tilde = terms.iter().any(|t| t.tilde);
        (typ.is_some().then_some(Term { tilde, typ }), false)
    }

    /// Sets inferred types to NIL that refer back to their type parameter,
    /// directly or indirectly. Substituting them would not end.
    pub fn kill_cycles(&mut self, tparams: &[Ty], inferred: &mut [Ty]) {
        let mut seen = HashSet::default();
        for t in tparams {
            self.find_cycle(*t, tparams, inferred, &mut seen);
        }
    }
    fn find_cycle(&mut self, typ: Ty, tparams: &[Ty], inferred: &mut [Ty], seen: &mut HashSet<Ty>) {
        let typ = self.unalias(typ);
        let index = tparams.iter().position(|t| *t == typ);
        if !seen.insert(typ) {
            // Other cycles are ordinary recursive types.
            if let Some(i) = index {
                inferred[i] = Ty::NIL;
            }
            return;
        }
        let vars = |c: &Checker, list: &[ObjId]| list.iter().map(|o| c.obj_type(*o)).collect::<Vec<_>>();
        let parts = match self.ty(typ) {
            Type::Array { elem, .. } | Type::Slice(elem) | Type::Pointer(elem) | Type::Chan { elem, .. } => vec![*elem],
            Type::Map { key, elem } => vec![*key, *elem],
            Type::Struct { fields: list, .. } | Type::Tuple(list) => vars(self, list),
            Type::Signature(s) => [vars(self, &s.params), vars(self, &s.results)].concat(),
            Type::Union(terms) => terms.iter().map(|t| t.typ).collect(),
            Type::Interface(it) => [vars(self, &it.methods), it.embeddeds.clone()].concat(),
            Type::Named(_) => self.named_type_args(typ).to_vec(),
            // Read the inferred type now: it may have been removed meanwhile.
            Type::TypeParam(_) => index.map(|i| inferred[i]).filter(|t| t.is_some()).into_iter().collect(),
            Type::Nil | Type::Basic(..) | Type::Alias(_) => vec![],
        };
        for t in parts {
            self.find_cycle(t, tparams, inferred, seen);
        }
        seen.remove(&typ);
    }
}
