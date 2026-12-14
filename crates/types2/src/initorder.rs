//! Port of types2/initorder.go: initialization order of package-level variables.

use crate::errors::ErrorDesc;
use crate::types::*;
use dyigo_syntax::hash::{HashMap, HashSet};
use std::collections::BTreeSet;

/// A node of the object dependency graph. An edge a->b means that a depends on b.
struct GraphNode {
    obj: ObjId,
    /// Consumers and dependencies of this node.
    pred: BTreeSet<usize>,
    succ: BTreeSet<usize>,
    /// Number of outstanding dependencies.
    ndeps: isize,
}

impl Checker {
    /// Computes `self.init_order` and reports initialization cycles.
    pub fn init_order(&mut self) {
        let mut nodes = self.dependency_graph();
        // Constants go first; then nodes are ordered by dependencies, then source order.
        let key = |c: &Checker, n: &GraphNode, i: usize| {
            let o = c.obj(n.obj);
            (!matches!(o.kind, ObjKind::Const { .. }), n.ndeps, o.order, i)
        };
        let mut queue: BTreeSet<_> =
            nodes.iter().enumerate().filter(|(_, n)| !self.is_func_obj(n.obj)).map(|(i, n)| key(self, n, i)).collect();

        // Repeatedly remove the node with the fewest dependencies. In a valid
        // program it has none left; otherwise there are cycles.
        let mut emitted = HashSet::default();
        while let Some((_, ndeps, _, i)) = queue.pop_first() {
            let obj = nodes[i].obj;
            if ndeps > 0 {
                // Nothing is found if obj only leads to a cycle; that is reported
                // for an object on it. Afterwards the cycle is broken, because
                // the dependency counts are reduced below.
                if let Some(cycle) = self.find_path(obj, obj, &mut HashSet::default()) {
                    self.report_cycle(&cycle);
                }
            }
            for p in nodes[i].pred.clone() {
                let queued = queue.remove(&key(self, &nodes[p], p));
                nodes[p].ndeps -= 1;
                if queued {
                    queue.insert(key(self, &nodes[p], p));
                }
            }

            // Record variables with initializers.
            let d = &self.obj_map[&obj];
            let (true, Some(rhs)) = (self.is_var(obj), d.init) else { continue };
            let lhs = if d.lhs.is_empty() { vec![obj] } else { d.lhs.clone() };
            // The variables of `a, b = f()` share one initializer.
            if emitted.insert(lhs[0]) {
                self.init_order.push(Initializer { lhs, rhs });
            }
        }
    }

    /// The reversed path of dependencies from `from` to `to`, if there is one.
    fn find_path(&self, from: ObjId, to: ObjId, seen: &mut HashSet<ObjId>) -> Option<Vec<ObjId>> {
        if !seen.insert(from) {
            return None;
        }
        let mut deps: Vec<ObjId> = self.obj_map[&from].deps.iter().copied().collect();
        deps.sort_by_key(|d| self.obj(*d).order);
        for d in deps {
            if d == to {
                return Some(vec![d]);
            }
            if let Some(mut path) = self.find_path(d, to, seen) {
                path.push(d);
                return Some(path);
            }
        }
        None
    }

    fn report_cycle(&mut self, cycle: &[ObjId]) {
        let mut obj = cycle[0];
        let (pos, name) = (self.obj(obj).pos, self.name(obj));
        if cycle.len() == 1 {
            self.error(pos, format!("initialization cycle: {name} refers to itself"));
            return;
        }
        let mut err = ErrorDesc::new();
        err.addf(pos, format!("initialization cycle for {name}"));
        for &next in cycle.iter().rev() {
            err.addf(self.obj(obj).pos, format!("{} refers to {}", self.obj(obj).name, self.obj(next).name));
            obj = next;
        }
        self.report(err);
    }

    /// The dependencies among constants and variables. Function nodes are in
    /// the result but disconnected: their edges are replaced by direct ones.
    fn dependency_graph(&self) -> Vec<GraphNode> {
        let is_dependency =
            |o: &ObjId| matches!(self.obj(*o).kind, ObjKind::Const { .. } | ObjKind::Var { .. } | ObjKind::Func { .. });
        let objs: Vec<ObjId> = self.obj_list.iter().copied().filter(is_dependency).collect();
        let index: HashMap<ObjId, usize> = objs.iter().enumerate().map(|(i, o)| (*o, i)).collect();
        let mut nodes: Vec<GraphNode> =
            objs.iter().map(|&obj| GraphNode { obj, pred: BTreeSet::new(), succ: BTreeSet::new(), ndeps: 0 }).collect();
        for (n, obj) in objs.iter().enumerate() {
            for d in self.obj_map[obj].deps.iter().filter_map(|d| index.get(d)) {
                nodes[n].succ.insert(*d);
                nodes[*d].pred.insert(n);
            }
        }

        // Mutually recursive functions are permitted, but would inflate the
        // dependency counts of variables. Expensive functions go last, because
        // edges are copied over and over.
        let mut funcs: Vec<usize> = (0..nodes.len()).filter(|&i| self.is_func_obj(nodes[i].obj)).collect();
        funcs.sort_by_key(|&i| nodes[i].pred.len() * nodes[i].succ.len());
        for n in funcs {
            let pred = std::mem::take(&mut nodes[n].pred);
            let succ = std::mem::take(&mut nodes[n].succ);
            for &p in pred.iter().filter(|&&p| p != n) {
                for &s in succ.iter().filter(|&&s| s != n) {
                    nodes[p].succ.insert(s);
                    nodes[s].pred.insert(p);
                }
                nodes[p].succ.remove(&n);
            }
            for &s in succ.iter().filter(|&&s| s != n) {
                nodes[s].pred.remove(&n);
            }
        }
        for n in &mut nodes {
            n.ndeps = n.succ.len() as isize;
        }
        nodes
    }
}

#[cfg(test)]
mod tests {
    use crate::check::synthetic_expr;
    use crate::types::*;
    use dyigo_syntax::ast::ExprKind;

    /// `decls` are names with dependencies, in source order. Names starting with
    /// `f` are functions, all others variables.
    fn order(decls: &[(&str, &[&str])]) -> (String, Vec<String>) {
        let source = std::rc::Rc::new(std::cell::RefCell::new(dyigo_syntax::SourceMap::default()));
        source.borrow_mut().add("p.go", &[b' '; 99]);
        let mut c = Checker::new(Config::default(), source);
        for (i, (name, _)) in decls.iter().enumerate() {
            let pos = i as u32 + 1;
            let is_func = name.starts_with('f');
            let o = if is_func {
                c.new_func(pos, PkgId::NIL, name, Ty::NIL)
            } else {
                c.new_var(VarKind::PackageVar, pos, PkgId::NIL, name, Ty::NIL)
            };
            c.obj_mut(o).order = pos;
            let init = (!is_func).then(|| synthetic_expr(pos, ExprKind::Bad));
            c.obj_map.insert(o, DeclInfo { init, ..DeclInfo::default() });
            c.obj_list.push(o);
        }
        let objs = c.obj_list.clone();
        for (i, (_, deps)) in decls.iter().enumerate() {
            let find = |d: &&str| objs[decls.iter().position(|x| x.0 == *d).unwrap()];
            c.obj_map.get_mut(&objs[i]).unwrap().deps = deps.iter().map(find).collect();
        }
        c.init_order();
        let names: Vec<String> = c.init_order.iter().map(|i| c.name(i.lhs[0]).to_string()).collect();
        (names.join(" "), c.errors.into_iter().map(|e| e.msg).collect())
    }

    #[test]
    fn dependencies_first() {
        assert_eq!(order(&[("a", &["c", "b"]), ("b", &["f"]), ("c", &["f"]), ("d", &[]), ("f", &["d"])]).0, "d b c a");
        // Recursive functions are no cycle.
        let (names, errors) = order(&[("a", &["f1"]), ("f1", &["f2"]), ("f2", &["f1", "b"]), ("b", &[])]);
        assert_eq!((names.as_str(), errors.len()), ("b a", 0));
    }

    #[test]
    fn cycles() {
        assert_eq!(order(&[("a", &["a"])]).1, ["initialization cycle: a refers to itself"]);
        let (_, errors) = order(&[("a", &["f"]), ("f", &["b"]), ("b", &["a"])]);
        assert_eq!(
            errors,
            ["initialization cycle for a\n\tp.go:1:1: a refers to f\n\tp.go:1:2: f refers to b\n\tp.go:1:3: b refers to a"]
        );
    }
}
