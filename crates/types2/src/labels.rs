//! Port of types2/labels.go.

use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::ast::*;
use dyigo_syntax::Pos;
use dyigo_syntax::hash::HashSet;

/// The label declarations of a block; `BlockId` refers to enclosing ones.
struct BlockInfo {
    parent: Option<BlockId>,
    /// Labeled statement to which this block belongs.
    lstmt: LabeledStmt,
    labels: HashSet<&'static str>,
}
type BlockId = usize;
type LabeledStmt = Option<(&'static str, &'static Stmt)>;

struct Labels {
    /// All labels of the function.
    all: ScopeId,
    blocks: Vec<BlockInfo>,
}

impl Labels {
    fn new_block(&mut self, parent: Option<BlockId>, lstmt: LabeledStmt) -> BlockId {
        self.blocks.push(BlockInfo { parent, lstmt, labels: HashSet::default() });
        self.blocks.len() - 1
    }
    fn enclosing(&self, b: BlockId) -> impl Iterator<Item = &BlockInfo> {
        std::iter::successors(Some(&self.blocks[b]), |b| b.parent.map(|p| &self.blocks[p]))
    }
    /// Is the label declared so far in this block or an enclosing one?
    fn goto_target(&self, b: BlockId, name: &str) -> bool {
        self.enclosing(b).any(|b| b.labels.contains(name))
    }
    /// The innermost enclosing statement with the label.
    fn enclosing_target(&self, b: BlockId, name: &str) -> Option<&'static Stmt> {
        self.enclosing(b).filter_map(|b| b.lstmt).find(|l| l.0 == name).map(|l| l.1)
    }
}

/// State of one statement list.
struct BlockState {
    b: BlockId,
    /// Position of the last variable declaration.
    var_decl_pos: Option<Pos>,
    /// Labels of goto statements whose target was not seen yet.
    fwd_jumps: Vec<&'static Ident>,
    /// Those of them before `var_decl_pos`.
    bad_jumps: Vec<&'static Ident>,
}

impl BlockState {
    fn record_var_decl(&mut self, pos: Pos) {
        self.var_decl_pos = Some(pos);
        self.bad_jumps = self.fwd_jumps.clone();
    }
}

impl Checker {
    /// Checks the labels and labeled branches of a function body.
    pub fn labels(&mut self, body: &'static Block) {
        let all = self.new_scope(ScopeId::NIL, body.pos, body.end);
        let mut l = Labels { all, blocks: vec![] };
        // Labels of the remaining jumps do not exist or are inside blocks.
        for jmp in self.block_branches(&mut l, None, None, &body.stmts) {
            let alt = self.scope_lookup(all, &jmp.name);
            let msg = if alt.is_some() {
                self.use_label(alt); // avoid another error
                format!("goto {} jumps into block", jmp.name)
            } else {
                format!("label {} not declared", jmp.name)
            };
            self.error(jmp.pos, msg);
        }
        let mut unused: Vec<ObjId> = self.scope(all).elems.values().copied().collect();
        unused.retain(|o| matches!(self.obj(*o).kind, ObjKind::Label { used: false }));
        unused.sort_by_key(|o| self.obj(*o).pos);
        for o in unused {
            self.soft_error(self.obj(o).pos, format!("label {} declared and not used", self.obj(o).name));
        }
    }

    fn use_label(&mut self, label: ObjId) {
        self.obj_mut(label).kind = ObjKind::Label { used: true };
    }

    /// Processes a statement list and returns its outgoing forward jumps.
    fn block_branches(
        &mut self, l: &mut Labels, parent: Option<BlockId>, lstmt: LabeledStmt, list: &'static [Stmt],
    ) -> Vec<&'static Ident> {
        let b = l.new_block(parent, lstmt);
        let mut st = BlockState { b, var_decl_pos: None, fwd_jumps: vec![], bad_jumps: vec![] };
        for s in list {
            self.stmt_branches(l, &mut st, None, s);
        }
        st.fwd_jumps
    }

    fn stmt_branches(&mut self, l: &mut Labels, st: &mut BlockState, lstmt: LabeledStmt, s: &'static Stmt) {
        match &s.kind {
            StmtKind::Decl(list) => {
                for d in list {
                    if let Decl::Var(d) = d {
                        st.record_var_decl(d.pos);
                    }
                }
            }
            StmtKind::Define { .. } => st.record_var_decl(s.pos),
            StmtKind::Labeled(label, stmt) => {
                let mut lstmt = lstmt;
                if label.name != "_" {
                    self.declare_label(l, st, label);
                    lstmt = Some((&label.name, stmt));
                }
                self.stmt_branches(l, st, lstmt, stmt);
            }
            // Branches without label are checked by `stmt`.
            StmtKind::Break(Some(label)) => {
                let valid = l.enclosing_target(st.b, &label.name).is_some_and(|t| {
                    matches!(
                        t.kind,
                        StmtKind::Switch { .. } | StmtKind::TypeSwitch { .. } | StmtKind::Select(_) | StmtKind::For { .. }
                            | StmtKind::Range { .. }
                    )
                });
                if valid {
                    self.record_label_use(l, label);
                } else {
                    self.error(label.pos, format!("invalid break label {}", label.name));
                }
            }
            StmtKind::Continue(Some(label)) => {
                let target = l.enclosing_target(st.b, &label.name);
                if target.is_some_and(|t| matches!(t.kind, StmtKind::For { .. } | StmtKind::Range { .. })) {
                    self.record_label_use(l, label);
                } else {
                    self.error(label.pos, format!("invalid continue label {}", label.name));
                }
            }
            StmtKind::Goto(label) => {
                if l.goto_target(st.b, &label.name) {
                    self.record_label_use(l, label);
                } else {
                    // The label may be declared later.
                    st.fwd_jumps.push(label);
                }
            }
            // Unresolved jumps of nested blocks become jumps of this one.
            StmtKind::Block(b) => self.nested_branches(l, st, lstmt, b),
            StmtKind::If { then, els, .. } => {
                self.nested_branches(l, st, lstmt, then);
                if let Some(els) = els {
                    self.stmt_branches(l, st, lstmt, els);
                }
            }
            StmtKind::Switch { cases, .. } | StmtKind::TypeSwitch { cases, .. } => {
                let b = l.new_block(Some(st.b), lstmt);
                for c in cases {
                    st.fwd_jumps.extend(self.block_branches(l, Some(b), None, &c.body));
                }
            }
            StmtKind::Select(cases) => {
                let b = l.new_block(Some(st.b), lstmt);
                for c in cases {
                    st.fwd_jumps.extend(self.block_branches(l, Some(b), None, &c.body));
                }
            }
            StmtKind::For { body, .. } | StmtKind::Range { body, .. } => self.nested_branches(l, st, lstmt, body),
            _ => {}
        }
    }

    fn nested_branches(&mut self, l: &mut Labels, st: &mut BlockState, lstmt: LabeledStmt, b: &'static Block) {
        let jumps = self.block_branches(l, Some(st.b), lstmt, &b.stmts);
        st.fwd_jumps.extend(jumps);
    }

    fn record_label_use(&mut self, l: &Labels, label: &'static Ident) {
        let obj = self.scope_lookup(l.all, &label.name);
        self.use_label(obj);
        self.record_use(label, obj);
    }

    fn declare_label(&mut self, l: &mut Labels, st: &mut BlockState, label: &'static Ident) {
        let name = label.name.as_str();
        let lbl = self.new_obj(ObjKind::Label { used: false }, label.pos, self.pkg, name, INVALID);
        let alt = self.scope_insert(l.all, lbl);
        if alt.is_some() {
            let mut err = ErrorDesc::new();
            err.soft = true;
            err.addf(label.pos, format!("label {name} already declared"));
            self.add_alt_decl(&mut err, alt);
            self.report(err);
        } else {
            l.blocks[st.b].labels.insert(name);
            self.record_def(label, lbl);
        }
        // Resolve matching forward jumps.
        let (matching, rest): (Vec<&Ident>, Vec<&Ident>) = st.fwd_jumps.iter().partition(|j| j.name == name);
        st.fwd_jumps = rest;
        for jmp in matching {
            self.use_label(lbl);
            self.record_use(jmp, lbl);
            let Some(pos) = st.var_decl_pos else { continue };
            if st.bad_jumps.iter().any(|j| std::ptr::eq(*j, jmp)) {
                let line = self.source.borrow().position(pos).line;
                self.soft_error(jmp.pos, format!("goto {name} jumps over variable declaration at line {line}"));
            }
        }
    }
}
