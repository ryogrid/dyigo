//! Stack frames of 1 GiB or more, which the oracle finds after code generation
//! (`CheckLargeStacks` in ssagen/pgen.go).
//!
//! Only the temporaries that can be so large are counted, as the oracle's order and walk
//! passes create them: variables of more than 128 kB are on the heap. Temporaries
//! of statements that follow each other share their space. Generic functions are left out.

use crate::sizes::{is_generic_func, literal_len};
use crate::walk::{self, Node};
use dyigo_syntax::ast::*;
use dyigo_syntax::{Error, Pos};
use dyigo_types2::{BuiltinId, Checker, Mode, ObjId, ObjKind, Ty, Type};
use dyigo_syntax::hash::HashMap;

const MAX_STACK_SIZE: i64 = 1 << 30;
/// ir.MaxStackVarSize
const MAX_STACK_VAR_SIZE: i64 = 128 << 10;
/// Sizes below are not worth to be counted.
const LARGE: i64 = 1 << 10;
/// Limits inlining (inlineMaxBudget and inlineExtraCallCost of inline/inl.go). Our nodes
/// are those of the syntax tree, so the decision is only roughly the same.
const INLINE_BUDGET: u32 = 80;
const CALL_COST: u32 = 57;

pub fn check(c: &mut Checker, files: &[&'static File]) -> Vec<Error> {
    let mut funcs = HashMap::default();
    for f in files {
        for d in &f.decls {
            let Decl::Func(d) = d else { continue };
            if let (Some(o), false) = (c.info.defs.get(&d.name.pos), is_generic_func(c, d)) {
                let noinline = f.pragmas.iter().any(|p| p.owner == Some(d.pos) && p.text.starts_with("go:noinline"));
                funcs.insert(*o, (&**d, noinline));
            }
        }
    }
    let mut s = Frames { c, funcs, inlined: HashMap::default(), frame: Frame::default(), body: &[] };
    let mut errors = vec![];
    for d in files.iter().flat_map(|f| &f.decls) {
        match d {
            Decl::Func(d) if !is_generic_func(s.c, d) => {
                if let (Some(b), Some(o)) = (&d.body, s.c.info.defs.get(&d.name.pos)) {
                    let sig = s.c.obj_type(*o);
                    s.function(d.pos, sig, &b.stmts, &mut errors);
                }
            }
            Decl::Func(_) => continue,
            _ => {}
        }
        walk::decl(d, false, &mut |n| {
            if let Node::Expr(e @ Expr { kind: ExprKind::FuncLit { body, .. }, .. }) = n {
                let sig = s.type_of(e);
                let sig = s.c.underlying(sig);
                s.function(e.pos, sig, &body.stmts, &mut errors);
            }
            true
        });
    }
    errors
}

#[derive(Default)]
struct Frame {
    /// The largest area for arguments and results of a called function.
    callee: i64,
    /// All variables that can be on the stack.
    vars: i64,
}

struct Frames<'a> {
    c: &'a mut Checker,
    /// Functions of the package, and whether they must not be inlined.
    funcs: HashMap<ObjId, (&'static FuncDecl, bool)>,
    /// Sizes of the locals of functions that can be inlined; `None` for others.
    inlined: HashMap<ObjId, Option<i64>>,
    frame: Frame,
    /// The function being measured.
    body: &'static [Stmt],
}

fn single(e: &[Expr]) -> Option<&Expr> {
    if let [x] = e { Some(dyigo_syntax::parser::unparen(x)) } else { None }
}

impl Frames<'_> {
    fn function(&mut self, pos: Pos, sig: Ty, body: &'static [Stmt], errors: &mut Vec<Error>) {
        let args = self.args_size(sig);
        let (locals, callee) = self.measure(body);
        let mb = |n: i64| n >> 20;
        let mut msg = format!("stack frame too large (>1GB): {} MB locals + {} MB args", mb(locals), mb(args));
        if args < MAX_STACK_SIZE && locals < MAX_STACK_SIZE {
            if locals.saturating_add(callee) < MAX_STACK_SIZE {
                return;
            }
            msg += &format!(" + {} MB callee", mb(callee));
        }
        errors.push(Error { pos, msg });
    }

    /// Sizes of the locals and of the area for called functions.
    fn measure(&mut self, body: &'static [Stmt]) -> (i64, i64) {
        let frame = std::mem::take(&mut self.frame);
        let outer = std::mem::replace(&mut self.body, body);
        let temps = self.stmts(body);
        self.body = outer;
        let f = std::mem::replace(&mut self.frame, frame);
        (temps.saturating_add(f.vars), f.callee)
    }

    // ---- types

    fn type_of(&self, e: &Expr) -> Ty {
        self.c.info.types.get(&e.id).map_or(Ty::NIL, |t| t.typ)
    }
    /// 0 if the size does not matter.
    fn size(&mut self, t: Ty) -> i64 {
        if t.is_nil() {
            return 0;
        }
        let s = match self.c.ty(t) {
            Type::Tuple(v) => v.clone().iter().map(|o| self.size(self.c.obj_type(*o))).sum(),
            _ => self.c.sizeof(t),
        };
        if s < LARGE { 0 } else { s }
    }
    fn size_of(&mut self, e: &Expr) -> i64 {
        let t = self.type_of(e);
        self.size(t)
    }
    /// The large parameters and results, which are not passed in registers.
    fn args_size(&mut self, sig: Ty) -> i64 {
        let Type::Signature(s) = self.c.ty(sig).clone() else { return 0 };
        let recv = s.recv.is_some().then_some(s.recv);
        recv.iter().chain(&*s.params).chain(&*s.results).map(|o| self.size(self.c.obj_type(*o))).sum()
    }
    fn underlying_of(&mut self, e: &Expr) -> Type {
        let t = self.type_of(e);
        let u = if t.is_nil() { t } else { self.c.underlying(t) };
        self.c.ty(u).clone()
    }
    fn is_constant(&self, e: &Expr) -> bool {
        self.c.info.types.get(&e.id).is_some_and(|t| t.mode == Mode::Constant)
    }
    fn object(&self, e: &Expr) -> Option<ObjId> {
        match &dyigo_syntax::parser::unparen(e).kind {
            ExprKind::Ident(_) => self.c.info.uses.get(&dyigo_syntax::parser::unparen(e).pos).copied(),
            ExprKind::Selector(_, sel) => self.c.info.uses.get(&sel.pos).copied(),
            _ => None,
        }
    }

    // ---- statements: the size of the temporaries that are alive at the same time

    fn stmts(&mut self, list: &'static [Stmt]) -> i64 {
        list.iter().map(|s| self.stmt(s)).max().unwrap_or(0)
    }
    fn opt(&mut self, s: &'static Option<Box<Stmt>>) -> i64 {
        s.iter().map(|s| self.stmt(s)).max().unwrap_or(0)
    }
    fn exprs<'b>(&mut self, list: impl IntoIterator<Item = &'b Expr>) -> i64 {
        list.into_iter().map(|e| self.expr(e)).max().unwrap_or(0)
    }
    fn clauses(&mut self, cases: &'static [CaseClause]) -> i64 {
        cases.iter().map(|c| self.exprs(c.exprs.iter().flatten()).max(self.stmts(&c.body))).max().unwrap_or(0)
    }
    /// Counts variables that are declared at these positions.
    fn declare(&mut self, pos: impl Iterator<Item = Pos>) {
        for p in pos {
            if let Some(o) = self.c.info.defs.get(&p).copied().filter(|o| o.is_some()) {
                let size = self.size(self.c.obj_type(o));
                if size <= MAX_STACK_VAR_SIZE {
                    self.frame.vars += size;
                }
            }
        }
    }

    fn stmt(&mut self, s: &'static Stmt) -> i64 {
        use StmtKind::*;
        match &s.kind {
            Empty | Break(_) | Continue(_) | Goto(_) | Fallthrough => 0,
            Expr(x) | IncDec(x, _) => self.expr(x),
            Send(x, y) => self.exprs([x, y]),
            // The arguments are stored in a closure.
            Go(x) | Defer(x) => match &x.kind {
                ExprKind::Call { fun, args, .. } => self.expr(fun).max(self.exprs(args)),
                _ => 0,
            },
            Assign { lhs, rhs, .. } => {
                let x = self.assign(lhs, rhs);
                x.max(self.exprs(lhs))
            }
            Define { lhs, rhs } => {
                self.declare(lhs.iter().map(|e| e.pos));
                self.assign(lhs, rhs)
            }
            Return(v) => {
                let call = single(v).filter(|x| matches!(x.kind, ExprKind::Call { .. }) && !self.is_constant(x));
                let result = call.map_or(0, |x| self.size_of(x));
                self.exprs(v).max(result)
            }
            Block(b) => self.stmts(&b.stmts),
            If { init, cond, then, els } => self.opt(init).max(self.expr(cond)).max(self.stmts(&then.stmts)).max(self.opt(els)),
            Switch { init, tag, cases } => self.opt(init).max(self.exprs(tag)).max(self.clauses(cases)),
            TypeSwitch { init, x, cases, .. } => self.opt(init).max(self.expr(x)).max(self.clauses(cases)),
            Select(cases) => cases.iter().map(|c| self.opt(&c.comm).max(self.stmts(&c.body))).max().unwrap_or(0),
            For { init, cond, post, body } => {
                self.opt(init).max(self.exprs(cond)).max(self.opt(post)).max(self.stmts(&body.stmts))
            }
            Range { key, value, define, x, body, .. } => {
                if *define {
                    self.declare(key.iter().chain(value).map(|e| e.pos));
                }
                // The loop works on a copy of an array if it needs the elements.
                let copied = value.as_ref().is_some_and(|v| !v.is_blank()) && matches!(self.underlying_of(x), Type::Array { .. });
                let copy = if copied { self.size_of(x) } else { 0 };
                let x = self.expr(x);
                x.max(self.stmts(&body.stmts)).saturating_add(copy)
            }
            Labeled(_, s) => self.stmt(s),
            Decl(d) => d.iter().map(|d| self.local(d)).max().unwrap_or(0),
        }
    }

    fn local(&mut self, d: &'static Decl) -> i64 {
        let Decl::Var(v) = d else { return 0 };
        self.declare(v.names.iter().map(|n| n.pos));
        if let ([n], [x]) = (&v.names[..], &v.values[..]) {
            return self.initial(n.pos, x);
        }
        let targets: Vec<_> = v.names.iter().map(|n| self.c.info.defs.get(&n.pos).map_or(Ty::NIL, |o| self.c.obj_type(*o))).collect();
        self.values(&targets, &v.values)
    }

    fn assign(&mut self, lhs: &'static [Expr], rhs: &'static [Expr]) -> i64 {
        let ([l], [r]) = (lhs, rhs) else { 
            let targets: Vec<_> = lhs.iter().map(|l| self.target(l)).collect();
            return self.values(&targets, rhs);
        };
        if self.c.info.defs.get(&l.pos).is_some_and(|o| o.is_some()) {
            return self.initial(l.pos, r);
        }
        let x = self.expr(r);
        // Elements of maps are assigned through a temporary.
        match &dyigo_syntax::parser::unparen(l).kind {
            ExprKind::Index(m, _) if matches!(self.underlying_of(m), Type::Map { .. }) => x.max(self.size_of(l)),
            _ => x,
        }
    }
    /// `rhs` is the value of the new variable at `pos`.
    fn initial(&mut self, pos: Pos, rhs: &'static Expr) -> i64 {
        let x = self.expr(rhs);
        let literal = dyigo_syntax::parser::unparen(rhs);
        if self.slice_literal(literal) > 0 && self.stays(self.c.info.defs[&pos]) {
            return x.saturating_add(self.slice_literal(literal));
        }
        x
    }
    /// The type of the variable that `e` denotes or declares; NIL for `_`.
    fn target(&self, e: &Expr) -> Ty {
        let new = self.c.info.defs.get(&e.pos).filter(|o| o.is_some());
        new.map_or_else(|| self.type_of(e), |o| self.c.obj_type(*o))
    }
    /// Several variables, with one value each or all from the same expression. Values
    /// converted to interfaces need no temporary of their own.
    fn values(&mut self, targets: &[Ty], rhs: &'static [Expr]) -> i64 {
        let x = self.exprs(rhs);
        if let (Some(r), true) = (single(rhs), targets.len() > 1) {
            let size = self.size_of(r);
            return match r.kind {
                ExprKind::Call { .. } => x.max(size),
                ExprKind::TypeAssert(..) => x.max(2 * size),
                _ => x,
            };
        }
        // Parallel assignment: the results of calls, and all others but the first, which
        // can be assigned last.
        let is_call = |r: &&Expr| matches!(r.kind, ExprKind::Call { .. });
        let large = |s: &mut Self, t: Ty, r: &Expr| if t.is_nil() { s.size_of(r) } else { s.size(t) };
        let (mut sum, mut first) = (0i64, true);
        for (r, t) in rhs.iter().zip(targets) {
            if is_call(&r) || (self.may_panic(r) && !std::mem::take(&mut first)) {
                sum = sum.saturating_add(large(self, *t, r));
            }
        }
        x.max(sum)
    }

    // ---- expressions

    /// Could the evaluation call a function, if only to panic (`mayCall`)?
    fn may_panic(&self, e: &Expr) -> bool {
        if self.is_constant(e) {
            return false;
        }
        match &e.kind {
            ExprKind::Star(_) | ExprKind::Index(..) | ExprKind::Slice(..) | ExprKind::TypeAssert(..) | ExprKind::Call { .. }
            | ExprKind::Unary(UnOp::Recv, _) => true,
            ExprKind::Selector(..) if self.c.info.selections.get(&e.id).is_some_and(|s| s.indirect) => true,
            ExprKind::FuncLit { .. } => false,
            _ => {
                let mut any = false;
                e.children(&mut |x| any |= self.may_panic(x));
                any
            }
        }
    }
    /// The total size of operands that are stored before their use.
    fn stored<'b>(&mut self, list: impl IntoIterator<Item = &'b Expr>) -> i64 {
        list.into_iter().map(|e| if self.may_panic(e) { self.size_of(e) } else { 0 }).sum()
    }

    /// The size of temporaries needed to evaluate `e`, without one for its value.
    fn expr(&mut self, e: &Expr) -> i64 {
        if self.is_constant(e) {
            return 0;
        }
        match &e.kind {
            ExprKind::FuncLit { .. } => 0,
            ExprKind::Call { fun, args, .. } => self.call(fun, args),
            // The values are stored directly.
            ExprKind::Unary(UnOp::Addr, x) if matches!(x.kind, ExprKind::CompositeLit { .. }) => {
                let mut n = 0;
                x.children(&mut |x| n = n.max(self.expr(x)));
                n
            }
            ExprKind::TypeAssert(x, Some(_)) => self.expr(x).max(self.size_of(e)),
            ExprKind::CompositeLit { elems, .. } => {
                let nested = self.exprs(elems.iter().map(|e| &e.value));
                if let Type::Slice(_) | Type::Map { .. } = self.underlying_of(e) {
                    return nested;
                }
                let literal = |e: &&Expr| matches!(dyigo_syntax::parser::unparen(e).kind, ExprKind::CompositeLit { .. });
                let values: Vec<_> = elems.iter().map(|e| &e.value).filter(|e| !literal(e)).collect();
                nested.max(self.stored(values))
            }
            ExprKind::Index(x, _) if matches!(x.kind, ExprKind::CompositeLit { .. }) && !self.is_static(x) => {
                let mut n = 0;
                e.children(&mut |x| n = n.max(self.expr(x)));
                let backing = self.slice_literal(x);
                n.saturating_add(self.size_of(x).max(backing))
            }
            _ => {
                let mut n = 0;
                e.children(&mut |x| n = n.max(self.expr(x)));
                n
            }
        }
    }

    fn call(&mut self, fun: &Expr, args: &[Expr]) -> i64 {
        let operands = self.expr(fun).max(self.exprs(args));
        match self.c.info.types.get(&fun.id).map(|t| t.mode) {
            Some(Mode::TypExpr) => return operands,
            Some(Mode::Builtin) => {
                let append = self.object(fun).is_some_and(|o| matches!(self.c.obj(o).kind, ObjKind::Builtin(BuiltinId::Append)));
                if append {
                    if let Type::Slice(elem) = self.underlying_of(&args[0]) {
                        // Not if they are converted to interfaces.
                        return if self.size(elem) > 0 { operands.max(self.stored(&args[1..])) } else { operands };
                    }
                }
                return operands;
            }
            _ => {}
        }
        // The parameters of an inlined function are variables.
        if let Some(locals) = self.object(fun).and_then(|o| self.inline(o)) {
            return operands.max(locals);
        }
        let Type::Signature(sig) = self.underlying_of(fun) else { return operands };
        if matches!(dyigo_syntax::parser::unparen(fun).kind, ExprKind::FuncLit { .. }) {
            return operands; // mostly inlined
        }
        let t = self.type_of(fun);
        let t = self.c.underlying(t);
        self.frame.callee = self.frame.callee.max(self.args_size(t));
        // Arguments that could panic are stored before the others are passed. Those of `...`
        // are in an array on the heap.
        let fixed = sig.params.len() - sig.variadic as usize;
        let held = match args {
            [x] if sig.params.len() > 1 => self.size_of(x),
            _ => args.iter().zip(&sig.params[..fixed]).map(|(a, p)| if self.may_panic(a) { self.size(self.c.obj_type(*p)) } else { 0 }).sum(),
        };
        operands.max(held)
    }

    /// The size of the locals of a function that is inlined.
    fn inline(&mut self, o: ObjId) -> Option<i64> {
        if let Some(x) = self.inlined.get(&o) {
            return *x;
        }
        self.inlined.insert(o, None); // not if recursive
        let (d, noinline) = *self.funcs.get(&o)?;
        let body = &d.body.as_ref()?.stmts;
        let (mut cost, mut ok) = (0, !noinline);
        walk::stmts(body, &mut |n| {
            cost += 1;
            match n {
                Node::Stmt(Stmt { kind: StmtKind::Go(_) | StmtKind::Defer(_) | StmtKind::Select(_), .. }) => ok = false,
                Node::Decl(Decl::Type(_), _) => ok = false,
                Node::Expr(Expr { kind: ExprKind::Call { fun, .. }, .. }) => match self.c.info.types.get(&fun.id).map(|t| t.mode) {
                    Some(Mode::TypExpr) => {}
                    Some(Mode::Builtin) => {
                        let o = self.object(fun);
                        ok &= !o.is_some_and(|o| matches!(self.c.obj(o).kind, ObjKind::Builtin(BuiltinId::Recover)));
                    }
                    _ => cost += CALL_COST,
                },
                _ => {}
            }
            ok && cost <= INLINE_BUDGET
        });
        if !ok || cost > INLINE_BUDGET {
            return None;
        }
        let (locals, _) = self.measure(body);
        self.inlined.insert(o, Some(locals));
        Some(locals)
    }

    /// Is the literal read-only data?
    fn is_static(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::CompositeLit { elems, .. } => elems.iter().all(|e| self.is_static(&e.value)),
            _ => self.is_constant(e),
        }
    }
    /// The size of the array for a slice literal, or 0.
    fn slice_literal(&mut self, e: &Expr) -> i64 {
        let ExprKind::CompositeLit { elems, .. } = &e.kind else { return 0 };
        let Type::Slice(elem) = self.underlying_of(e) else { return 0 };
        let size = self.c.sizeof(elem).max(0).saturating_mul(literal_len(self.c, elems));
        if size < LARGE { 0 } else { size }
    }

    /// Is the variable, a slice, only used in ways that let its array be on the stack? This
    /// covers direct uses; where the oracle's escape analysis finds more, we
    /// accept the function.
    fn stays(&self, v: ObjId) -> bool {
        let is_v = |e: &Expr| matches!(e.kind, ExprKind::Ident(_)) && self.c.info.uses.get(&e.pos) == Some(&v);
        let (mut all, mut harmless, mut needed) = (0, 0, 0);
        walk::stmts(self.body, &mut |n| {
            match n {
                Node::Expr(e) if is_v(e) => all += 1,
                Node::Expr(Expr { kind: ExprKind::Index(x, _), .. }) if is_v(x) => needed += 1,
                Node::Stmt(Stmt { kind: StmtKind::Range { x, .. }, .. }) if is_v(x) => needed += 1,
                Node::Expr(Expr { kind: ExprKind::Call { fun, args, .. }, .. }) => {
                    let Some(o) = self.object(fun) else { return true };
                    let n = args.iter().filter(|a| is_v(a)).count();
                    let f = self.c.obj(o);
                    match f.kind {
                        ObjKind::Builtin(BuiltinId::Len | BuiltinId::Cap) => harmless += n,
                        ObjKind::Func { .. } if &*f.name == "KeepAlive" && self.c.package(f.pkg).path == "runtime" => needed += n,
                        _ => {}
                    }
                }
                Node::Stmt(Stmt { kind: StmtKind::Assign { lhs, rhs, .. }, .. }) => {
                    harmless += lhs.iter().zip(rhs).filter(|(l, r)| l.is_blank() && is_v(r)).count();
                }
                _ => {}
            }
            true
        });
        needed > 0 && needed + harmless == all
    }
}
