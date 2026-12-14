//! Range over functions. The loop body becomes a function literal returning
//! whether to go on; leaving it by other means records a code that is acted on
//! after the call. Oracle: cmd/compile/internal/rangefunc/rewrite.go.

use crate::expr::not;
use crate::{Jump, Lower, Target, TE};
use dyigo_syntax::ast;
use dyigo_tir::*;
use dyigo_types2::E;

// States of a loop body (internal/abi/rangefuncconsts.go).
const DONE: i64 = 0;
const READY: i64 = 1;
const PANIC: i64 = 2;
const EXHAUSTED: i64 = 3;
const MISSED_PANIC: i64 = 4;

/// State of the function literal made from a loop body.
pub(crate) struct RangeBody {
    state: VarId,
    /// Jumps out of the body that the loop has to continue, with their targets.
    jumps: Vec<(Jump, usize)>,
}

fn int() -> Ty {
    Basic::Int.ty()
}

impl Lower<'_> {
    fn set_int(&mut self, v: VarId, n: i64) {
        self.set_var(v, TE::int(int(), n));
    }
    fn is_int(&mut self, v: VarId, n: i64) -> TE {
        let x = self.var(v);
        self.compare(CmpOp::Eq, x, TE::int(int(), n))
    }

    /// Transfers control to a target in the function at depth `depth` of `fx`.
    pub(crate) fn jump(&mut self, j: Jump, depth: usize) {
        let cur = self.fx.len() - 1;
        if cur == depth {
            match j {
                Jump::Break(l) => self.push(Stmt::Break(l)),
                Jump::Continue(l) => self.push(Stmt::Continue(l)),
                Jump::Goto(l) => self.push(Stmt::Goto(l)),
                Jump::Return => self.push(Stmt::Return),
                Jump::EndRange => self.leave_body(),
            }
            return;
        }
        // Leave this loop body; the code after the loop continues the jump.
        let r = self.fx[cur].range.as_mut().expect("only loop bodies are left by jumps");
        let code = match r.jumps.iter().position(|x| *x == (j, depth)) {
            Some(i) => i,
            None => {
                r.jumps.push((j, depth));
                r.jumps.len() - 1
            }
        } as i64 + 1;
        let next = self.next_var();
        self.set_int(next, code);
        self.leave_body();
    }

    /// Ends the loop whose body is the current function.
    fn leave_body(&mut self) {
        let cur = self.fx.last().unwrap();
        let (f, state) = (cur.id, cur.range.as_ref().unwrap().state);
        self.set_int(state, DONE);
        let r = self.p.funcs[f as usize].results[0];
        self.set_var(r, TE::bool(false));
        self.push(Stmt::Return);
    }

    /// The variable for the code of a pending jump. Every loop has its own: it
    /// belongs to the function containing the loop.
    fn next_var(&mut self) -> VarId {
        let cur = self.fx.last().unwrap();
        self.next_of(cur.range.as_ref().unwrap().state)
    }
    /// `#next` is declared right after `#state`.
    fn next_of(&self, state: VarId) -> VarId {
        state + 1
    }

    pub(crate) fn range_func(
        &mut self, key: Option<E>, value: Option<E>, define: bool, x: E, body: &'static ast::Block, label: Option<&str>,
    ) {
        let f = self.expr(x);
        let f = self.temp(f);
        let Kind::Func(sig) = self.p.types.ukind(f.ty).clone() else { unreachable!() };
        let yield_type = sig.params[0];
        let state = self.new_var(".state", int());
        let next = self.new_var(".next", int());
        debug_assert_eq!(next, self.next_of(state));
        self.push(Stmt::Declare(state, TE::int(int(), READY)));
        self.push(Stmt::Declare(next, TE::int(int(), 0)));

        let old = define && self.fx.last().unwrap().old_loops;
        debug_assert!(!old, "range over func needs go1.23");
        let mut jumps = vec![];
        let closure = self.closure(yield_type, "range", |l, params| {
            // Calling the body again after it ended is an error.
            let ready = l.is_int(state, READY);
            let s = l.var(state);
            l.push(Stmt::If(not(ready), vec![Stmt::PanicRangeState(s)], vec![]));
            l.set_int(state, PANIC);
            l.collect_labels(&body.stmts);
            let cont = l.new_label();
            let d = l.fx.len() - 1;
            let t = Target { label: label.map(Into::into), brk: (Jump::EndRange, d), cont: Some((Jump::Break(cont), d)) };
            let cur = l.fx.last_mut().unwrap();
            cur.range = Some(RangeBody { state, jumps: vec![] });
            cur.targets.push(t);
            let stmts = l.block(|l| {
                let mut p = params.into_iter();
                let targets = [key, value].into_iter().filter_map(|e| Some((Some(e?), p.next()?))).collect();
                l.set_all(define, targets);
                l.stmts(&body.stmts);
            });
            l.push(Stmt::Block { label: cont, body: stmts });
            l.set_int(state, READY);
            let r = l.p.funcs[l.cur() as usize].results[0];
            l.set_var(r, TE::bool(true));
            l.push(Stmt::Return);
            jumps = l.fx.last_mut().unwrap().range.take().unwrap().jumps;
        });
        self.push(Stmt::Call { dsts: vec![], callee: Callee::Value(f), args: vec![closure], link: Link::Known });

        // A panic in the body must not have been swallowed by the iterator.
        let missed = self.is_int(state, PANIC);
        self.push(Stmt::If(missed, vec![Stmt::PanicRangeState(TE::int(int(), MISSED_PANIC))], vec![]));
        self.set_int(state, EXHAUSTED);
        for (i, (j, depth)) in jumps.into_iter().enumerate() {
            let c = self.is_int(next, i as i64 + 1);
            let stmts = self.block(|l| l.jump(j, depth));
            self.push(Stmt::If(c, stmts, vec![]));
        }
    }
}
