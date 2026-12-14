//! Port of types2/validtype.go.

use crate::types::*;

impl Checker {
    /// Verifies that the Named type `typ` does not contain itself. (Cycles via
    /// aliases, as in `type A = [10]A`, are detected by `obj_decl`.)
    pub fn valid_type(&mut self, typ: Ty) {
        self.valid_type0(typ, &mut vec![], &mut vec![]);
    }
    /// `nest` is the stack of types whose memory contains `typ`. A type found in
    /// its own nest is invalid. `path` is the full path of named types, for
    /// error messages.
    ///
    /// A type parameter stands for the type argument of the innermost instance.
    /// That argument must be checked in the nest where the instance occurs, i.e.
    /// without the instance itself. Otherwise, given
    ///
    /// ```text
    /// type A[P any] struct { _ B[P] }
    /// type B[P any] struct { _ P }
    /// ```
    ///
    /// we would find B[P] inside of B[P] in A[A[string]], which is valid.
    fn valid_type0(&mut self, typ: Ty, nest: &mut Vec<Ty>, path: &mut Vec<Ty>) -> bool {
        let t = self.unalias(typ);
        match self.ty(t) {
            Type::Array { elem, .. } => {
                let elem = *elem;
                self.valid_type0(elem, nest, path)
            }
            Type::Struct { fields, .. } => {
                let fields = fields.clone();
                fields.iter().all(|f| self.valid_type0(self.obj_type(*f), nest, path))
            }
            Type::Union(terms) => {
                let terms = terms.clone();
                terms.iter().all(|t| self.valid_type0(t.typ, nest, path))
            }
            Type::Interface(it) => it.embeddeds.clone().into_iter().all(|t| self.valid_type0(t, nest, path)),
            Type::Named(_) => {
                let orig = self.named_origin(t);
                if nest.iter().any(|e| self.identical(*e, t)) {
                    // t occurs in the declaration of its origin, so that is
                    // invalid however it is instantiated. The origin can't be
                    // imported, since imported packages are valid.
                    self.named_mut(orig).from_rhs = INVALID;
                    // Everything in nest is also in path.
                    let start = path.iter().position(|p| self.identical(*p, t)).expect("cycle start not found");
                    let cycle: Vec<ObjId> = path[start..].iter().map(|t| self.named(*t).obj).collect();
                    self.cycle_error(&cycle, 0);
                    return false;
                }
                self.named_unpack(orig);
                let rhs = self.named_rhs(orig);
                nest.push(t);
                path.push(t);
                let valid = self.valid_type0(rhs, nest, path);
                nest.pop();
                path.pop();
                valid
            }
            Type::TypeParam(_) => {
                let Some(inst) = nest.last().copied() else { return true };
                // The lists may differ in length if there were errors. Type
                // parameters of an enclosing function are ignored.
                let index = self.named_type_params(inst).iter().position(|p| *p == t);
                let Some(targ) = index.and_then(|i| self.named_type_args(inst).get(i).copied()) else { return true };
                nest.pop();
                let valid = self.valid_type0(targ, nest, path);
                nest.push(inst);
                valid
            }
            _ => true,
        }
    }
}
