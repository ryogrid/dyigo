//! Checks labels and branches of function bodies, which the oracle's compiler
//! does in the parser. Port of syntax/branches.go.

use crate::ast::*;
use crate::{Error, Pos, SourceMap};
use std::collections::HashMap;

struct Label {
    /// Index of the block containing the declaration.
    parent: usize,
    stmt: *const Stmt,
    pos: Pos,
    used: bool,
}
struct Block {
    parent: Option<usize>,
    start: Pos,
    /// The labeled statement this is the body of.
    lstmt: Option<*const Stmt>,
}
#[derive(Clone, Copy, PartialEq)]
enum Breaks {
    None,
    Loop,
    Select,
    Switch { types: bool, cases: usize },
}
#[derive(Clone, Copy)]
struct Targets {
    breaks: Breaks,
    continues: bool,
    /// Index of the enclosing case clause.
    case: Option<usize>,
}
struct Checker<'a> {
    map: &'a SourceMap,
    errors: Vec<Error>,
    labels: HashMap<&'a str, Label>,
    blocks: Vec<Block>,
}

/// Checks all functions of a file.
pub fn check_branches(f: &File, map: &SourceMap) -> Vec<Error> {
    let mut errors = vec![];
    for d in &f.decls {
        match d {
            Decl::Func(d) => d.body.iter().for_each(|b| body(b, map, &f.broken_bodies, &mut errors)),
            Decl::Var(v) => v.values.iter().for_each(|e| literals(e, map, &f.broken_bodies, &mut errors)),
            _ => {}
        }
    }
    errors
}

fn body(b: &Block_, map: &SourceMap, broken: &[Pos], errors: &mut Vec<Error>) {
    // Function literals are checked on their own.
    walk_stmts(&b.stmts, &mut |e| literals(e, map, broken, errors));
    if broken.contains(&b.pos) {
        return;
    }
    let mut c = Checker { map, errors: vec![], labels: HashMap::new(), blocks: vec![] };
    let none = Targets { breaks: Breaks::None, continues: false, case: None };
    for (name, pos) in c.block(None, none, None, b.pos, &b.stmts) {
        match c.labels.get_mut(&*name.name) {
            Some(l) => {
                l.used = true;
                let start = c.map.position(c.blocks[l.parent].start);
                c.err(pos, format!("goto {} jumps into block starting at {start}", name.name));
            }
            None => c.err(pos, format!("label {} not defined", name.name)),
        }
    }
    let unused: Vec<_> = c.labels.iter().filter(|l| !l.1.used).map(|(n, l)| (l.pos, n.to_string())).collect();
    for (pos, n) in unused {
        c.err(pos, format!("label {n} defined and not used"));
    }
    errors.append(&mut c.errors);
}
type Block_ = crate::ast::Block;

fn literals(e: &Expr, map: &SourceMap, broken: &[Pos], errors: &mut Vec<Error>) {
    if let ExprKind::FuncLit { body: b, .. } = &e.kind {
        body(b, map, broken, errors);
        return;
    }
    e.children(&mut |x| literals(x, map, broken, errors));
}

fn walk_stmts(v: &[Stmt], f: &mut dyn FnMut(&Expr)) {
    use StmtKind::*;
    for s in v {
        match &s.kind {
            Empty | Break(_) | Continue(_) | Goto(_) | Fallthrough => {}
            Expr(x) | IncDec(x, _) | Go(x) | Defer(x) => f(x),
            Send(x, y) => {
                f(x);
                f(y);
            }
            Assign { lhs, rhs, .. } | Define { lhs, rhs } => lhs.iter().chain(rhs).for_each(&mut *f),
            Return(v) => v.iter().for_each(&mut *f),
            Block(b) => walk_stmts(&b.stmts, f),
            If { init, cond, then, els } => {
                init.iter().for_each(|s| walk_stmts(std::slice::from_ref(s), f));
                f(cond);
                walk_stmts(&then.stmts, f);
                els.iter().for_each(|s| walk_stmts(std::slice::from_ref(s), f));
            }
            Switch { init, tag, cases } => {
                init.iter().for_each(|s| walk_stmts(std::slice::from_ref(s), f));
                tag.iter().for_each(&mut *f);
                for c in cases {
                    c.exprs.iter().flatten().for_each(&mut *f);
                    walk_stmts(&c.body, f);
                }
            }
            TypeSwitch { init, x, cases, .. } => {
                init.iter().for_each(|s| walk_stmts(std::slice::from_ref(s), f));
                f(x);
                cases.iter().for_each(|c| walk_stmts(&c.body, f));
            }
            Select(cases) => {
                for c in cases {
                    c.comm.iter().for_each(|s| walk_stmts(std::slice::from_ref(s), f));
                    walk_stmts(&c.body, f);
                }
            }
            For { init, cond, post, body } => {
                init.iter().chain(post).for_each(|s| walk_stmts(std::slice::from_ref(s), f));
                cond.iter().for_each(&mut *f);
                walk_stmts(&body.stmts, f);
            }
            Range { x, body, .. } => {
                f(x);
                walk_stmts(&body.stmts, f);
            }
            Labeled(_, s) => walk_stmts(std::slice::from_ref(s), f),
            Decl(d) => {
                for d in d {
                    if let crate::ast::Decl::Var(v) = d {
                        v.values.iter().for_each(&mut *f);
                    }
                }
            }
        }
    }
}

impl<'a> Checker<'a> {
    fn err(&mut self, pos: Pos, msg: String) {
        self.errors.push(Error { pos, msg });
    }

    fn in_block(&self, mut b: Option<usize>, f: impl Fn(usize, &Block) -> bool) -> bool {
        while let Some(i) = b {
            if f(i, &self.blocks[i]) {
                return true;
            }
            b = self.blocks[i].parent;
        }
        false
    }
    /// The enclosing statement with this label; `Err` if it does not enclose.
    fn enclosing(&mut self, b: usize, name: &str) -> Option<Result<*const Stmt, ()>> {
        let l = self.labels.get_mut(name)?;
        l.used = true;
        let s = l.stmt;
        Some(if self.in_block(Some(b), |_, x| x.lstmt == Some(s)) { Ok(s) } else { Err(()) })
    }

    /// Checks a block and returns its unresolved forward gotos.
    fn block(&mut self, parent: Option<usize>, t: Targets, lstmt: Option<*const Stmt>, start: Pos, list: &'a [Stmt]) -> Vec<(&'a Ident, Pos)> {
        self.blocks.push(Block { parent, start, lstmt });
        let b = self.blocks.len() - 1;
        let mut fwd: Vec<(&'a Ident, Pos)> = vec![];
        // The latest variable declaration and the gotos it would be jumped over by.
        let mut var: Option<(Pos, String, Vec<Pos>)> = None;
        for (i, s) in list.iter().enumerate() {
            let mut s = s;
            let mut lstmt = None;
            while let StmtKind::Labeled(l, inner) = &s.kind {
                if l.name != "_" {
                    if let Some(old) = self.labels.get(&*l.name) {
                        let at = self.map.position(old.pos);
                        self.err(l.pos, format!("label {} already defined at {at}", l.name));
                    } else {
                        self.labels.insert(&l.name, Label { parent: b, stmt: &**inner, pos: l.pos, used: false });
                    }
                    for (_, pos) in fwd.extract_if(.., |g| g.0.name == l.name) {
                        self.labels.get_mut(&*l.name).unwrap().used = true;
                        if let Some((vpos, name, bad)) = &var {
                            if bad.contains(&pos) {
                                let at = self.map.position(*vpos);
                                let msg = format!("goto {} jumps over declaration of {name} at {at}", l.name);
                                self.err(pos, msg);
                            }
                        }
                    }
                    lstmt = Some(&**inner as *const Stmt);
                }
                s = inner;
            }
            let declare = |pos, name| Some((pos, name, fwd.iter().map(|g| g.1).collect()));
            let inner = Targets { case: None, ..t };
            match &s.kind {
                StmtKind::Decl(d) => {
                    if let Some(v) = d.iter().find_map(|d| if let Decl::Var(v) = d { Some(v) } else { None }) {
                        var = declare(v.pos, v.names[0].name.clone());
                    }
                }
                StmtKind::Define { lhs, .. } => {
                    let names: Vec<_> = lhs.iter().map(|e| self.map.expr_string(e)).collect();
                    var = declare(s.pos, names.join(", "));
                }
                StmtKind::Break(None) if t.breaks == Breaks::None => self.err(s.pos, "break is not in a loop, switch, or select".into()),
                StmtKind::Continue(None) if !t.continues => self.err(s.pos, "continue is not in a loop".into()),
                StmtKind::Fallthrough => {
                    let msg = match t.breaks {
                        Breaks::Switch { types: true, .. } => "cannot fallthrough in type switch",
                        Breaks::Switch { cases, .. } if t.case.is_some() && i + 1 == list.len() => {
                            if t.case == Some(cases - 1) { "cannot fallthrough final case in switch" } else { "" }
                        }
                        _ => "fallthrough statement out of place",
                    };
                    if !msg.is_empty() {
                        self.err(s.pos, msg.into());
                    }
                }
                StmtKind::Break(Some(l)) => match self.enclosing(b, &l.name) {
                    None => self.err(l.pos, format!("break label not defined: {}", l.name)),
                    Some(Ok(x)) if matches!(unsafe { &(*x).kind }, StmtKind::For { .. } | StmtKind::Range { .. } | StmtKind::Switch { .. } | StmtKind::TypeSwitch { .. } | StmtKind::Select(_)) => {}
                    _ => self.err(l.pos, format!("invalid break label {}", l.name)),
                },
                StmtKind::Continue(Some(l)) => match self.enclosing(b, &l.name) {
                    None => self.err(l.pos, format!("continue label not defined: {}", l.name)),
                    Some(Ok(x)) if matches!(unsafe { &(*x).kind }, StmtKind::For { .. } | StmtKind::Range { .. }) => {}
                    _ => self.err(l.pos, format!("invalid continue label {}", l.name)),
                },
                StmtKind::Goto(l) => {
                    let parent = self.labels.get_mut(&*l.name).map(|x| {
                        x.used = true;
                        x.parent
                    });
                    if !parent.is_some_and(|p| self.in_block(Some(b), |i, _| i == p)) {
                        fwd.push((l, l.pos));
                    }
                }
                StmtKind::Block(x) => fwd.extend(self.block(Some(b), inner, lstmt, x.pos, &x.stmts)),
                StmtKind::If { then, els, .. } => {
                    fwd.extend(self.block(Some(b), inner, lstmt, then.pos, &then.stmts));
                    if let Some(e) = els {
                        fwd.extend(self.block(Some(b), inner, lstmt, e.pos, std::slice::from_ref(e)));
                    }
                }
                StmtKind::For { body, .. } | StmtKind::Range { body, .. } => {
                    let t = Targets { breaks: Breaks::Loop, continues: true, case: None };
                    fwd.extend(self.block(Some(b), t, lstmt, body.pos, &body.stmts));
                }
                StmtKind::Switch { cases, .. } | StmtKind::TypeSwitch { cases, .. } => {
                    let types = matches!(s.kind, StmtKind::TypeSwitch { .. });
                    for (i, c) in cases.iter().enumerate() {
                        let t = Targets { breaks: Breaks::Switch { types, cases: cases.len() }, case: Some(i), ..t };
                        fwd.extend(self.block(Some(b), t, lstmt, c.pos, &c.body));
                    }
                }
                StmtKind::Select(cases) => {
                    for c in cases {
                        let t = Targets { breaks: Breaks::Select, ..inner };
                        fwd.extend(self.block(Some(b), t, lstmt, c.pos, &c.body));
                    }
                }
                _ => {}
            }
        }
        fwd
    }
}
