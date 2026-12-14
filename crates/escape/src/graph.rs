//! The graph of locations and its solution. Oracle: graph.go, solve.go and leaks.go of
//! cmd/compile/internal/escape.

use dyigo_tir::FuncId;
use std::collections::VecDeque;

pub type LocId = u32;

// Pseudo-locations, in every batch.
pub const HEAP: LocId = 0;
pub const MUTATOR: LocId = 1;
pub const CALLEE: LocId = 2;
pub const BLANK: LocId = 3;

/// The address outlives the function or the iteration of the loop.
pub const ESCAPES: u8 = 1;
/// Memory that pointers in the location lead to may be modified.
pub const MUTATES: u8 = 2;
/// Closures in the location may be called without tracking their results.
pub const CALLS: u8 = 4;

/// Goes to a result of the function, but to no other place that outlives it. Only with `Graph::returns`.
pub const RETURNED: u8 = 8;

/// The least number of dereferences on the way from a parameter to the heap, to the pointer of
/// an assignment, to the callee of a call, to each of the first results, and to the memory that each
/// of the first parameters points to. The oracle does not have the latter: there, all stores through pointers
/// are stores to the heap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Leaks([u8; 17]);

pub const RESULTS: usize = 5;
const RESULT0: usize = 3;
pub const CONTENTS: usize = 8;
const CONTENT0: usize = RESULT0 + RESULTS;
/// What is returned in memory of the caller.
pub const BUFFER: usize = CONTENT0 + CONTENTS;

impl Leaks {
    pub fn get(&self, sink: usize) -> Option<i32> {
        (self.0[sink] > 0).then(|| self.0[sink] as i32 - 1)
    }
    pub fn result(&self, i: usize) -> Option<i32> {
        if i < RESULTS { self.get(RESULT0 + i) } else { None }
    }
    pub fn content(&self, i: usize) -> Option<i32> {
        if i < CONTENTS { self.get(CONTENT0 + i) } else { None }
    }
    pub fn add(&mut self, sink: usize, derefs: i32) {
        let v = (derefs + 1).min(255) as u8;
        if self.0[sink] == 0 || v < self.0[sink] {
            self.0[sink] = v;
        }
    }
    /// Removes what the way to the heap covers.
    pub fn optimize(&mut self) {
        let heap = self.0[HEAP as usize];
        if heap > 0 {
            self.0[1..].iter_mut().filter(|x| **x >= heap).for_each(|x| *x = 0);
        }
    }
}

/// Memory of a variable or an allocation.
#[derive(Clone, Default)]
pub struct Location {
    pub func: FuncId,
    /// The number of loops around it in the function, from 1.
    pub depth: i32,
    pub attrs: u8,
    pub param: bool,
    /// The number of the result, for result variables.
    pub result: Option<usize>,
    /// For what a parameter points to: the number of the parameter. It belongs to the callers.
    pub content: Option<usize>,
    /// For closure objects.
    pub closure: Option<FuncId>,
    pub leaks: Leaks,
    /// Where values come from, with the number of dereferences; -1 for addresses.
    pub edges: Vec<(LocId, i32)>,

    // State of a walk.
    derefs: i32,
    walk: u32,
    queued: u32,
    in_todo: bool,
}

/// Where a value goes.
#[derive(Clone, Copy)]
pub struct Hole {
    pub dst: LocId,
    pub derefs: i32,
}

impl Hole {
    pub fn to(dst: LocId) -> Hole {
        Hole { dst, derefs: 0 }
    }
    pub fn deref(self) -> Hole {
        Hole { derefs: self.derefs + 1, ..self }
    }
    pub fn shift(self, n: i32) -> Hole {
        Hole { derefs: self.derefs + n, ..self }
    }
    pub fn addr(self) -> Hole {
        assert!(self.derefs >= 0, "address of an address");
        Hole { derefs: self.derefs - 1, ..self }
    }
}

/// What the solution has to know of functions.
pub trait Funcs {
    /// The function around a closure.
    fn outer(&self, f: FuncId) -> Option<FuncId>;
    /// The locations of the results, if the function belongs to the batch.
    fn results(&self, f: FuncId) -> Vec<LocId>;
}

#[derive(Clone)]
pub struct Graph {
    pub locs: Vec<Location>,
    /// Closures whose results go to unknown places.
    lost: Vec<FuncId>,
    /// Finds what could be in memory of the caller: addresses that only results hold get `RETURNED`.
    pub returns: bool,
    /// Memory for the caller holds addresses of such memory.
    pub nested: bool,
}

impl Graph {
    pub fn new() -> Graph {
        let mut g = Graph { locs: vec![], lost: vec![], returns: false, nested: false };
        for attrs in [ESCAPES | MUTATES | CALLS, MUTATES, CALLS, 0] {
            g.locs.push(Location { attrs, func: FuncId::MAX, ..Location::default() });
        }
        g
    }
    pub fn add(&mut self, func: FuncId, depth: i32) -> LocId {
        self.locs.push(Location { func, depth, ..Location::default() });
        self.locs.len() as LocId - 1
    }
    pub fn has(&self, l: LocId, attr: u8) -> bool {
        self.locs[l as usize].attrs & attr != 0
    }

    pub fn flow(&mut self, k: Hole, src: LocId) {
        if k.dst == BLANK || (k.dst == src && k.derefs >= 0) {
            return;
        }
        if self.has(k.dst, ESCAPES) && k.derefs < 0 {
            self.locs[src as usize].attrs |= ESCAPES | MUTATES | CALLS;
            return;
        }
        let edges = &mut self.locs[k.dst as usize].edges;
        if edges.last() != Some(&(src, k.derefs)) {
            edges.push((src, k.derefs));
        }
    }

    /// Finds the attributes of all locations and the leaks of parameters: one walk from each
    /// location, and another one whenever it gets an attribute.
    pub fn solve(&mut self, funcs: &dyn Funcs) {
        let mut todo: VecDeque<LocId> = (0..self.locs.len() as LocId).filter(|l| *l != BLANK && self.matters(*l)).collect();
        todo.iter().for_each(|l| self.locs[*l as usize].in_todo = true);
        let mut walk = 0;
        while let Some(root) = todo.pop_front() {
            self.locs[root as usize].in_todo = false;
            walk += 1;
            self.walk(root, walk, &mut todo, funcs);
        }
    }
    /// Can a walk from the location find anything? That from a parameter finds that its value
    /// escapes with its address.
    fn matters(&self, l: LocId) -> bool {
        let l = &self.locs[l as usize];
        !l.edges.is_empty() || l.closure.is_some() || l.param
    }
    fn enqueue(&mut self, l: LocId, todo: &mut VecDeque<LocId>) {
        if !self.matters(l) || std::mem::replace(&mut self.locs[l as usize].in_todo, true) {
            return;
        }
        if self.has(l, ESCAPES) { todo.push_front(l) } else { todo.push_back(l) }
    }

    /// Computes the least number of dereferences from `root` to all other locations with the
    /// algorithm of Bellman and Ford. There are no infinite negative cycles, since
    /// intermediate numbers are at least 0.
    fn walk(&mut self, root: LocId, walk: u32, all: &mut VecDeque<LocId>, funcs: &dyn Funcs) {
        self.locs[root as usize].walk = walk;
        self.locs[root as usize].derefs = 0;
        if let (Some(f), true) = (self.locs[root as usize].closure, self.has(root, CALLS)) {
            if !self.lost.contains(&f) {
                self.lost.push(f);
                for r in funcs.results(f) {
                    self.enqueue(r, all);
                }
            }
        }
        let mut todo = VecDeque::from([root]);
        while let Some(l) = todo.pop_front() {
            let root_attrs = self.locs[root as usize].attrs;
            self.locs[l as usize].queued = 0;
            let mut derefs = self.locs[l as usize].derefs;
            let mut new = 0;
            if derefs < 0 {
                // The address of l goes to root, but not what l holds: root = &l; l = x
                derefs = 0;
                // What a parameter points to is not ours: where that goes, the callers find from the parameter.
                if self.locs[l as usize].content.is_none() && self.outlives(root, l, funcs) {
                    new |= ESCAPES | MUTATES | CALLS;
                }
                let r = &self.locs[root as usize];
                if self.returns && (r.result.is_some() || r.attrs & RETURNED != 0) {
                    new |= RETURNED | MUTATES | CALLS;
                    self.nested |= r.result.is_none();
                }
            }
            if derefs == 0 {
                new |= root_attrs & (MUTATES | CALLS);
            }
            if self.locs[l as usize].param {
                if self.outlives(root, l, funcs) {
                    let r = &self.locs[root as usize];
                    // A result that does not escape itself?
                    let own = !self.has(root, ESCAPES) && r.func == self.locs[l as usize].func;
                    let result = r.result.filter(|i| *i < RESULTS && own).map(|i| RESULT0 + i);
                    let content = r.content.filter(|i| *i < CONTENTS && own).map(|i| CONTENT0 + i);
                    let buffer = (self.returns && own && r.attrs & RETURNED != 0).then_some(BUFFER);
                    self.locs[l as usize].leaks.add(result.or(content).or(buffer).unwrap_or(HEAP as usize), derefs);
                }
                for (attr, sink) in [(MUTATES, MUTATOR), (CALLS, CALLEE)] {
                    if root_attrs & attr != 0 {
                        self.locs[l as usize].leaks.add(sink as usize, derefs);
                    }
                }
            }
            if new & !self.locs[l as usize].attrs != 0 {
                self.locs[l as usize].attrs |= new;
                self.enqueue(l, all);
                if self.has(l, ESCAPES) {
                    continue;
                }
            }
            for i in 0..self.locs[l as usize].edges.len() {
                let (src, n) = self.locs[l as usize].edges[i];
                let d = derefs + n;
                let s = &mut self.locs[src as usize];
                if s.attrs & ESCAPES == 0 && (s.walk != walk || s.derefs > d) {
                    s.walk = walk;
                    s.derefs = d;
                    if s.queued != walk {
                        s.queued = walk;
                        todo.push_back(src);
                    }
                }
            }
        }
    }

    /// May values in `l` be used when `other`, on the stack, does not exist any more?
    fn outlives(&self, l: LocId, other: LocId, funcs: &dyn Funcs) -> bool {
        if self.has(l, ESCAPES) {
            return true;
        }
        if l == MUTATOR || l == CALLEE {
            return false;
        }
        if self.locs[l as usize].content.is_some() {
            return true;
        }
        let contains = |f: FuncId, mut c: FuncId| {
            while let Some(o) = funcs.outer(c) {
                if o == f {
                    return true;
                }
                c = o;
            }
            false
        };
        let (a, b) = (&self.locs[l as usize], &self.locs[other as usize]);
        if self.returns && b.func == a.func && (a.result.is_some() || a.attrs & RETURNED != 0) {
            // Once per call only.
            return b.param || b.depth > 1;
        }
        if a.result.is_some() {
            // What callers do with results is unknown, unless all calls of a closure are known.
            return !contains(b.func, a.func) || self.lost.contains(&a.func);
        }
        (a.func == b.func && a.depth < b.depth) || contains(a.func, b.func)
    }
}
