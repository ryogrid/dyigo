//! Port of types2/context.go. The context finds identical instances by hash, to
//! avoid duplicates and to end instantiation cycles. There is a single one, so
//! the local contexts of the oracle are not needed.

use crate::types::*;
use crate::typestring::TypeWriter;
use dyigo_syntax::hash::HashSet;

/// Finds identical instances by hash.
#[derive(Default)]
pub struct Context {
    // Interior mutability, because hashing happens under shared borrows.
    ids: std::cell::RefCell<dyigo_syntax::hash::HashMap<Ty, usize>>,
    /// Instances by hash: origin, type arguments, instance.
    pub map: dyigo_syntax::hash::HashMap<String, Vec<(Ty, TyList, Ty)>>,
}

impl Context {
    /// A unique number for an origin type (`getID`).
    pub fn get_id(&self, t: Ty) -> usize {
        let mut ids = self.ids.borrow_mut();
        let n = ids.len();
        *ids.entry(t).or_insert(n)
    }
}

impl Checker {
    /// A hash of `orig` instantiated with `targs`. Collisions are permitted.
    pub fn instance_hash(&mut self, orig: Ty, targs: &[Ty]) -> String {
        let mut seen = HashSet::default();
        for t in targs {
            self.prepare_hash(*t, &mut seen);
        }
        let mut w = TypeWriter::hasher(self, &self.ctxt);
        w.buf.push_str(&self.ctxt.get_id(orig).to_string());
        w.type_list(targs);
        w.buf
    }
    /// The hasher only has shared access. Resolves the aliases and computes the
    /// type sets it will look at.
    fn prepare_hash(&mut self, t: Ty, seen: &mut HashSet<Ty>) {
        if !seen.insert(t) {
            return;
        }
        match self.ty(t) {
            Type::Nil | Type::Basic(..) | Type::TypeParam(_) => {}
            Type::Alias(a) => {
                let targs = a.targs.clone();
                self.prepare_all(&targs, seen);
                let t = self.unalias(t);
                self.prepare_hash(t, seen);
            }
            Type::Named(_) => {
                let targs = self.named_type_args(t);
                self.prepare_all(&targs, seen);
            }
            Type::Array { elem, .. } | Type::Slice(elem) | Type::Pointer(elem) | Type::Chan { elem, .. } => {
                self.prepare_hash(*elem, seen)
            }
            Type::Map { key, elem } => {
                let (key, elem) = (*key, *elem);
                self.prepare_hash(key, seen);
                self.prepare_hash(elem, seen);
            }
            Type::Struct { fields: vars, .. } | Type::Tuple(vars) => {
                let vars = vars.clone();
                self.prepare_vars(&vars, seen);
            }
            Type::Signature(s) => {
                let s = s.clone();
                for p in s.tparams.iter() {
                    self.prepare_hash(self.tparam(*p).bound, seen);
                }
                self.prepare_vars(&s.params, seen);
                self.prepare_vars(&s.results, seen);
            }
            Type::Union(terms) => {
                for t in terms.clone().iter() {
                    self.prepare_hash(t.typ, seen);
                }
            }
            Type::Interface(it) => {
                let embeddeds = if it.implicit { it.embeddeds.clone() } else { vec![] };
                self.prepare_all(&embeddeds, seen);
                let s = self.iface_type_set(t);
                self.prepare_vars(&s.methods, seen);
                for t in &s.terms {
                    self.prepare_hash(t.typ, seen);
                }
            }
        }
    }
    fn prepare_all(&mut self, list: &[Ty], seen: &mut HashSet<Ty>) {
        for t in list {
            self.prepare_hash(*t, seen);
        }
    }
    fn prepare_vars(&mut self, list: &[ObjId], seen: &mut HashSet<Ty>) {
        for o in list {
            self.prepare_hash(self.obj_type(*o), seen);
        }
    }
    /// The instance of `orig` with `targs` recorded before, or NIL.
    pub fn ctxt_lookup(&mut self, h: &str, orig: Ty, targs: &[Ty]) -> Ty {
        for (o, args, inst) in self.ctxt.map.get(h).cloned().unwrap_or_default() {
            if self.identical_instance(orig, targs, o, &args) {
                return inst;
            }
        }
        Ty::NIL
    }
    /// Records `inst` unless an identical type is known, which is then returned.
    pub fn ctxt_update(&mut self, h: String, orig: Ty, targs: &[Ty], inst: Ty) -> Ty {
        for (_, _, known) in self.ctxt.map.get(&h).cloned().unwrap_or_default() {
            if self.identical(inst, known) {
                return known;
            }
        }
        self.ctxt.map.entry(h).or_default().push((orig, targs.into(), inst));
        inst
    }
}
