//! Port of types2/return.go: terminating statements.

use crate::check::unparen;
use crate::types::*;
use dyigo_syntax::ast::*;

impl Checker {
    /// Is `s`, which has the given label or "", a terminating statement?
    pub fn is_terminating(&self, s: &'static Stmt, label: &str) -> bool {
        match &s.kind {
            StmtKind::Decl(_) | StmtKind::Empty | StmtKind::Send(..) | StmtKind::IncDec(..) | StmtKind::Assign { .. }
            | StmtKind::Define { .. } | StmtKind::Go(_) | StmtKind::Defer(_) | StmtKind::Break(_) | StmtKind::Continue(_) => false,
            StmtKind::Labeled(l, s) => self.is_terminating(s, &l.name),
            // Calls of the predeclared panic.
            StmtKind::Expr(x) => self.env.is_panic.contains(&unparen(x).id),
            StmtKind::Return(_) | StmtKind::Goto(_) | StmtKind::Fallthrough => true,
            StmtKind::Block(b) => self.is_terminating_list(&b.stmts, ""),
            StmtKind::If { then, els, .. } => {
                els.as_ref().is_some_and(|e| self.is_terminating_list(&then.stmts, "") && self.is_terminating(e, ""))
            }
            StmtKind::Switch { cases, .. } | StmtKind::TypeSwitch { cases, .. } => {
                cases.iter().all(|c| self.is_terminating_list(&c.body, "") && !has_break_list(&c.body, label, true))
                    && cases.iter().any(|c| c.exprs.is_none())
            }
            StmtKind::Select(cases) => {
                cases.iter().all(|c| self.is_terminating_list(&c.body, "") && !has_break_list(&c.body, label, true))
            }
            // Loops with a range clause terminate, so control continues after them.
            StmtKind::Range { .. } => false,
            StmtKind::For { cond, body, .. } => cond.is_none() && !has_break_list(&body.stmts, label, true),
        }
    }

    pub fn is_terminating_list(&self, list: &'static [Stmt], label: &str) -> bool {
        // Trailing empty statements are permitted.
        let last = list.iter().rev().find(|s| !matches!(s.kind, StmtKind::Empty));
        last.is_some_and(|s| self.is_terminating(s, label))
    }
}

/// Does `s` contain a break referring to `label` or, if `implicit`, an unlabeled
/// one referring to the closest enclosing statement?
fn has_break(s: &Stmt, label: &str, implicit: bool) -> bool {
    match &s.kind {
        StmtKind::Break(None) => implicit,
        StmtKind::Break(Some(l)) => l.name == label,
        StmtKind::Labeled(_, s) => has_break(s, label, implicit),
        StmtKind::Block(b) => has_break_list(&b.stmts, label, implicit),
        StmtKind::If { then, els, .. } => {
            has_break_list(&then.stmts, label, implicit) || els.as_ref().is_some_and(|s| has_break(s, label, implicit))
        }
        StmtKind::Switch { cases, .. } | StmtKind::TypeSwitch { cases, .. } => {
            !label.is_empty() && cases.iter().any(|c| has_break_list(&c.body, label, false))
        }
        StmtKind::Select(cases) => !label.is_empty() && cases.iter().any(|c| has_break_list(&c.body, label, false)),
        StmtKind::For { body, .. } | StmtKind::Range { body, .. } => {
            !label.is_empty() && has_break_list(&body.stmts, label, false)
        }
        _ => false,
    }
}

fn has_break_list(list: &[Stmt], label: &str, implicit: bool) -> bool {
    list.iter().any(|s| has_break(s, label, implicit))
}

#[cfg(test)]
mod tests {
    use crate::types::*;
    use dyigo_syntax::ast::*;

    #[test]
    fn terminating_statements() {
        let c = Checker::new(Config::default(), Default::default());
        for (body, want) in [
            ("", false),
            ("return", true),
            ("x()", false),
            ("{ goto L }", true),
            ("if x { return }", false),
            ("if x { return } else { return }", true),
            ("if x { return } else if y { return }", false),
            ("for {}", true),
            ("for x {}", false),
            ("for range x {}", false),
            ("for { break }", false),
            ("for { for { break } }", true),
            ("L: for { for { break L } }", false),
            ("L: for { switch { case x: break L } }", false),
            ("for { select { case <-x: break } }", true),
            ("select {}", true),
            ("select { case <-x: return; default: break }", false),
            ("switch { case x: return }", false),
            ("switch { case x: return; default: return }", true),
            ("switch { case x: fallthrough; default: return }", true),
            ("L: switch { default: if x { break L }; return }", false),
            ("switch x.(type) { default: return }", true),
        ] {
            let src = format!("package p; func f() {{ {body} }}");
            let file = dyigo_syntax::parser::parse_file(src.as_bytes(), 0, &mut 0).expect(body);
            let file: &'static File = Box::leak(Box::new(file));
            let Decl::Func(f) = &file.decls[0] else { panic!() };
            assert_eq!(c.is_terminating_list(&f.body.as_ref().unwrap().stmts, ""), want, "{body}");
        }
    }
}
