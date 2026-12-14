//! Port of types2/mono.go: detects unbounded recursive instantiation, which
//! monomorphisation could not compile.
//!
//! The vertices of a graph are type parameters and the types declared in generic
//! functions. Instantiating a type parameter adds an edge to it from everything
//! its type argument mentions, with weight 0 if the argument is just that, and 1
//! if it is derived from it. A local type has an edge of weight 1 from each type
//! parameter in scope. Cycles of positive weight are errors.

use crate::errors::ErrorDesc;
use crate::types::*;
use crate::typestring::{Qualifier, TypeWriter};
use dyigo_syntax::Pos;
use dyigo_syntax::hash::HashMap;

#[derive(Default)]
pub struct MonoGraph {
    vertices: Vec<MonoVertex>,
    edges: Vec<MonoEdge>,
    /// Method receiver type parameters to those of the receiver's type.
    canon: HashMap<Ty, Ty>,
    /// Vertices by defined type or (canonical) type parameter. `None` if the
    /// type doesn't need one.
    name_idx: HashMap<ObjId, Option<usize>>,
}

struct MonoVertex {
    /// Weight of the heaviest known path to this vertex.
    weight: i64,
    /// The previous edge in that path, and its length.
    pre: usize,
    len: usize,
    obj: ObjId,
}

struct MonoEdge {
    dst: usize,
    src: usize,
    weight: i64,
    pos: Pos,
    typ: Ty,
}

impl MonoGraph {
    /// Records that `tpar` is the canonical type parameter for the method type
    /// parameter `mpar`.
    pub fn record_canon(&mut self, mpar: Ty, tpar: Ty) {
        self.canon.insert(mpar, tpar);
    }
    fn add_vertex(&mut self, obj: ObjId) -> usize {
        self.vertices.push(MonoVertex { weight: 0, pre: 0, len: 0, obj });
        self.vertices.len() - 1
    }
    fn add_edge(&mut self, dst: usize, src: usize, weight: i64, pos: Pos, typ: Ty) {
        self.edges.push(MonoEdge { dst, src, weight, pos, typ });
    }
}

impl Checker {
    /// Reports an instantiation cycle, if there is one.
    pub fn monomorph(&mut self) {
        // Bellman-Ford for the heaviest paths, until nothing changes or a path
        // has as many edges as there are vertices.
        let g = &mut self.mono;
        let mut again = true;
        while again {
            again = false;
            for (i, e) in g.edges.iter().enumerate() {
                let w = g.vertices[e.src].weight + e.weight;
                if w <= g.vertices[e.dst].weight {
                    continue;
                }
                let len = g.vertices[e.src].len + 1;
                let n = g.vertices.len();
                let dst = &mut g.vertices[e.dst];
                dst.pre = i;
                dst.len = len;
                if len == n {
                    let v = e.dst;
                    return self.report_instance_loop(v);
                }
                dst.weight = w;
                again = true;
            }
        }
    }
    fn report_instance_loop(&mut self, mut v: usize) {
        let g = &self.mono;
        // The path to v contains a cycle but v need not be on it. Walk back
        // until a vertex repeats, and drop those visited before it.
        let mut stack = vec![];
        while !stack.contains(&v) {
            stack.push(v);
            v = g.edges[g.vertices[v].pre].src;
        }
        let start = stack.iter().position(|x| *x == v).unwrap();

        let mut err = ErrorDesc::new();
        err.addf(self.obj(g.vertices[v].obj).pos, "instantiation cycle:");
        for v in &stack[start..] {
            let edge = &g.edges[g.vertices[*v].pre];
            let obj = self.obj(g.vertices[edge.dst].obj);
            let mut w = TypeWriter::new(self, Qualifier::Relative);
            w.typ(edge.typ);
            let how = if matches!(self.ty(obj.typ), Type::Named(_)) { "implicitly parameterized by" } else { "instantiated as" };
            err.addf(edge.pos, format!("{} {how} {}", obj.name, w.buf));
        }
        self.report(err);
    }

    /// Records the instantiation of `tparams` with `targs`. `xlist` are the type
    /// argument expressions, as far as given (`mono.recordInstance`).
    pub fn mono_record_instance(&mut self, pos: Pos, tparams: &[Ty], targs: &[Ty], xlist: &[E]) {
        for (i, (tpar, targ)) in tparams.iter().zip(targs).enumerate() {
            let pos = xlist.get(i).map_or(pos, |x| x.start());
            // Cycles only occur within a package.
            if self.obj(self.tparam(*tpar).obj).pkg == self.pkg {
                self.mono_assign(pos, *tpar, *targ, *targ);
            }
        }
    }
    /// Adds edges to `tpar` from everything mentioned in `typ`, a part of `targ`.
    fn mono_assign(&mut self, pos: Pos, tpar: Ty, targ: Ty, typ: Ty) {
        // The oracle compares the unaliased part with the original argument.
        let typ = self.unalias(typ);
        let weight = (typ != targ) as i64;
        match self.ty(typ) {
            Type::TypeParam(_) => {
                let src = self.tparam_vertex(typ);
                let dst = self.tparam_vertex(tpar);
                self.mono.add_edge(dst, src, weight, pos, targ);
            }
            Type::Named(_) => {
                if let Some(src) = self.local_named_vertex(self.named_origin(typ)) {
                    let dst = self.tparam_vertex(tpar);
                    self.mono.add_edge(dst, src, weight, pos, targ);
                }
                for t in self.named_type_args(typ).iter() {
                    self.mono_assign(pos, tpar, targ, *t);
                }
            }
            Type::Array { elem, .. } | Type::Slice(elem) | Type::Pointer(elem) | Type::Chan { elem, .. } => {
                self.mono_assign(pos, tpar, targ, *elem)
            }
            Type::Map { key, elem } => {
                let (key, elem) = (*key, *elem);
                self.mono_assign(pos, tpar, targ, key);
                self.mono_assign(pos, tpar, targ, elem);
            }
            Type::Interface(_) => {
                let s = self.iface_type_set(typ);
                self.mono_assign_all(pos, tpar, targ, &s.methods);
            }
            Type::Signature(s) => {
                let (params, results) = (s.params.clone(), s.results.clone());
                self.mono_assign_all(pos, tpar, targ, &params);
                self.mono_assign_all(pos, tpar, targ, &results);
            }
            Type::Struct { fields, .. } => {
                let fields = fields.clone();
                self.mono_assign_all(pos, tpar, targ, &fields);
            }
            _ => {}
        }
    }
    fn mono_assign_all(&mut self, pos: Pos, tpar: Ty, targ: Ty, list: &[ObjId]) {
        for o in list {
            self.mono_assign(pos, tpar, targ, self.obj_type(*o));
        }
    }
    /// The vertex of a declared type, if it depends on type parameters in scope.
    fn local_named_vertex(&mut self, named: Ty) -> Option<usize> {
        let obj = self.named_obj(named);
        let Object { pkg, parent, pos, .. } = *self.obj(obj);
        let root = self.package(self.pkg).scope;
        if pkg != self.pkg || parent == root {
            return None;
        }
        if let Some(idx) = self.mono.name_idx.get(&obj) {
            return *idx;
        }
        let mut idx = None;
        let mut scope = parent;
        while scope.is_some() && scope != root {
            for elem in self.scope(scope).elems.values().copied().collect::<Vec<_>>() {
                let Object { pos: epos, typ, .. } = *self.obj(elem);
                if self.is_type_name(elem) && !self.is_alias(elem) && epos < pos && matches!(self.ty(typ), Type::TypeParam(_)) {
                    let dst = *idx.get_or_insert_with(|| self.mono.add_vertex(obj));
                    let src = self.tparam_vertex(typ);
                    self.mono.add_edge(dst, src, 1, pos, typ);
                }
            }
            scope = self.scope(scope).parent;
        }
        self.mono.name_idx.insert(obj, idx);
        idx
    }
    fn tparam_vertex(&mut self, tpar: Ty) -> usize {
        let tpar = self.mono.canon.get(&tpar).copied().unwrap_or(tpar);
        let obj = self.tparam(tpar).obj;
        if let Some(Some(idx)) = self.mono.name_idx.get(&obj) {
            return *idx;
        }
        let idx = self.mono.add_vertex(obj);
        self.mono.name_idx.insert(obj, Some(idx));
        idx
    }
}
