//! Port of types2/scope.go.

use crate::store::is_exported;
use crate::types::*;
use dyigo_syntax::Pos;

impl Checker {
    pub fn new_scope(&mut self, parent: ScopeId, pos: Pos, end: Pos) -> ScopeId {
        self.scopes.push(Scope { parent, pos, end, ..Scope::default() });
        let s = ScopeId(self.scopes.len() as u32 - 1);
        // The universe does not record its children.
        if parent.is_some() && parent != self.universe {
            self.scopes[parent.0 as usize].children.push(s);
        }
        s
    }
    pub fn scope(&self, s: ScopeId) -> &Scope {
        &self.scopes[s.0 as usize]
    }
    pub fn scope_mut(&mut self, s: ScopeId) -> &mut Scope {
        &mut self.scopes[s.0 as usize]
    }
    /// The object in exactly this scope, or NIL.
    pub fn scope_lookup(&self, s: ScopeId, name: &str) -> ObjId {
        self.scope(s).elems.get(name).copied().unwrap_or_default()
    }
    pub fn scope_lookup_ignoring_case(&self, s: ScopeId, name: &str, exported: bool) -> Vec<ObjId> {
        let same = |n: &str| n.to_lowercase() == name.to_lowercase();
        self.scope(s).elems.iter().filter(|(n, _)| (!exported || is_exported(n)) && same(n)).map(|(_, o)| *o).collect()
    }
    /// Inserts `o` and sets its parent. Returns an existing object of the same
    /// name instead, or NIL on success.
    pub fn scope_insert(&mut self, s: ScopeId, o: ObjId) -> ObjId {
        let name = self.name(o);
        let alt = self.scope_lookup(s, &name);
        if alt.is_some() {
            return alt;
        }
        self.scope_mut(s).elems.insert(name, o);
        if self.obj(o).parent.is_nil() {
            self.obj_mut(o).parent = s;
        }
        ObjId::NIL
    }
    /// Looks `name` up from the current scope outwards (`environment.lookupScope`).
    pub fn env_lookup_scope(&self, name: &str) -> (ScopeId, ObjId) {
        let mut s = self.env.scope;
        while s.is_some() {
            let o = self.scope_lookup(s, name);
            if o.is_some() {
                return (s, o);
            }
            s = self.scope(s).parent;
        }
        (ScopeId::NIL, ObjId::NIL)
    }
    pub fn env_lookup(&self, name: &str) -> ObjId {
        self.env_lookup_scope(name).1
    }
}
