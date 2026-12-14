//! Port of types2/cycles.go.

use crate::types::*;
use dyigo_syntax::ast::ExprKind;
use dyigo_syntax::hash::HashMap;

impl Checker {
    /// Reports direct cycles among package-level type declarations: those that
    /// lead from type name to type name, without any type literal in between.
    pub fn direct_cycles(&mut self) {
        // The path index of names being processed; `None` if done.
        let mut path_idx = HashMap::default();
        for o in self.obj_list.clone() {
            if self.is_type_name(o) {
                self.direct_cycle(o, &mut path_idx);
            }
        }
    }
    /// Follows the declarations from `tname`. Each name is traversed only once.
    fn direct_cycle(&mut self, mut tname: ObjId, path_idx: &mut HashMap<ObjId, Option<usize>>) {
        let mut path: Vec<ObjId> = vec![];
        loop {
            match path_idx.get(&tname) {
                Some(None) => break,
                Some(Some(start)) => {
                    let cycle = &path[*start..];
                    self.obj_mut(tname).typ = INVALID;
                    let first = self.first_in_src(cycle);
                    self.cycle_error(cycle, first);
                    break;
                }
                None => {}
            }
            path_idx.insert(tname, Some(path.len()));
            path.push(tname);

            // Aliases are treated like other declarations. If the type is not a
            // type name declared in this package, there is no cycle.
            let Some(tdecl) = self.obj_map.get(&tname).and_then(|d| d.tdecl) else { break };
            let ExprKind::Ident(rhs) = &tdecl.ty.kind else { break };
            let next = self.scope_lookup(self.package(self.pkg).scope, rhs);
            if !self.is_type_name(next) {
                break;
            }
            tname = next;
        }
        for t in path {
            path_idx.insert(t, None);
        }
    }

    /// Does `t` have an underlying type? Otherwise it is part of a cycle, which
    /// is reported.
    pub fn is_complete(&mut self, t: Ty) -> bool {
        let (obj, rhs) = match self.ty(t) {
            Type::Alias(a) => (a.obj, a.from_rhs),
            Type::Named(n) => (n.obj, n.from_rhs),
            _ => return true,
        };
        if let Some(i) = self.obj_path_idx.get(&obj) {
            let cycle = self.obj_path[*i..].to_vec();
            let first = self.first_in_src(&cycle);
            self.cycle_error(&cycle, first);
            return false;
        }
        // Walk through names: given `type A B; type B [unsafe.Sizeof(A{})]int`,
        // A has no underlying type at A{}.
        self.is_complete(rhs)
    }
}
