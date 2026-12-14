//! Limits of the sizes of types, which `CalcSize` in types/size.go checks for all types
//! that the compiler meets. As there, every type is computed once, and errors are
//! reported at the declaration or local variable being compiled.
//!
//! Bodies of generic functions are not checked: the oracle does so for each instance.

use crate::walk::{self, Node};
use dyigo_syntax::ast::*;
use dyigo_syntax::{Error, Pos};
use dyigo_types2::constant::int64_val;
use dyigo_types2::{Checker, Mode, ObjId, Ty, Type};
use dyigo_syntax::hash::{HashMap, HashSet};

/// MAXWIDTH of amd64/galign.go
const MAX_WIDTH: i64 = 1 << 50;

pub fn check(c: &mut Checker, files: &[&'static File]) -> Vec<Error> {
    let mut s = Sizes { c, done: HashMap::default(), checked: HashSet::default(), queue: vec![], errors: vec![], pos: 0 };
    for d in files.iter().flat_map(|f| &f.decls) {
        match d {
            Decl::Const(_) => {}
            Decl::Type(t) if !t.tparams.is_empty() => {}
            Decl::Type(t) => s.defined(t.name.pos),
            Decl::Var(v) => s.variables(v),
            Decl::Func(d) => {
                s.pos = d.name.pos;
                if !is_generic_func(s.c, d) {
                    let o = s.c.info.defs.get(&d.name.pos).copied().unwrap_or_default();
                    s.object(o);
                    d.body.iter().for_each(|b| walk::stmts(&b.stmts, &mut |n| s.node(n)));
                }
            }
        }
    }
    s.errors
}

/// Does the function have type parameters, of its own or its receiver's?
pub fn is_generic_func(c: &Checker, d: &FuncDecl) -> bool {
    let sig = c.info.defs.get(&d.name.pos).map(|o| c.ty(c.obj_type(*o)));
    !matches!(sig, Some(Type::Signature(s)) if s.tparams.is_empty() && s.rparams.is_empty())
}

/// The length of an array or slice with these elements.
pub fn literal_len(c: &Checker, elems: &[Element]) -> i64 {
    let (mut next, mut len) = (0i64, 0);
    for e in elems {
        if let Some(i) = e.key.as_ref().and_then(|k| int64_val(c.info.types.get(&k.id)?.val.as_ref()?)) {
            next = i;
        }
        next = next.saturating_add(1);
        len = len.max(next);
    }
    len
}

struct Sizes<'a> {
    c: &'a mut Checker,
    /// Size and alignment; `None` if they depend on type parameters.
    done: HashMap<Ty, Option<(i64, i64)>>,
    /// Types whose parts have been queued by `check`.
    checked: HashSet<Ty>,
    /// Parts of types that do not influence their size. They are computed after them,
    /// since types can refer to themselves.
    queue: Vec<(Part, Pos)>,
    errors: Vec<Error>,
    /// Where errors are reported (base.Pos).
    pos: Pos,
}

enum Part {
    Type(Ty),
    ChanElem(Ty),
    Map(Ty, Ty),
    /// All parameters and results of a function type.
    Args(Ty),
}

fn align_up(x: i64, a: i64) -> i64 {
    x.saturating_add(a - 1) & !(a - 1)
}

impl Sizes<'_> {
    fn error(&mut self, msg: String) {
        self.errors.push(Error { pos: self.pos, msg });
    }

    // ---- where types occur

    fn object(&mut self, o: ObjId) {
        if o.is_some() {
            self.check(self.c.obj_type(o));
        }
    }
    /// The object declared at `pos`.
    fn defined(&mut self, pos: Pos) {
        if let Some(o) = self.c.info.defs.get(&pos).copied().filter(|o| o.is_some()) {
            self.pos = pos;
            self.object(o);
        }
    }
    fn variables(&mut self, v: &'static ValueSpec) {
        v.names.iter().for_each(|n| self.defined(n.pos));
        v.values.iter().for_each(|e| walk::expr(e, &mut |n| self.node(n)));
    }

    fn node(&mut self, n: Node) -> bool {
        match n {
            // Compiled only where used.
            Node::Decl(Decl::Const(_) | Decl::Type(_), _) => return false,
            Node::Decl(Decl::Var(v), _) => {
                self.variables(v);
                return false;
            }
            Node::Decl(Decl::Func(_), _) => {}
            Node::Stmt(s) => match &s.kind {
                StmtKind::Define { lhs, .. } => lhs.iter().for_each(|e| self.defined(e.pos)),
                StmtKind::Range { key, value, define: true, .. } => key.iter().chain(value).for_each(|e| self.defined(e.pos)),
                _ => {}
            },
            Node::Expr(e) => {
                let Some(x) = self.c.info.types.get(&e.id).cloned() else { return true };
                if matches!(x.mode, Mode::Builtin | Mode::NoValue) {
                    return true;
                }
                self.check(x.typ);
                if x.val.is_some() {
                    return false; // the operands are not evaluated
                }
                if let ExprKind::CompositeLit { elems, .. } = &e.kind {
                    let u = self.c.underlying(x.typ);
                    if let Type::Slice(elem) = *self.c.ty(u) {
                        // The array that the slice refers to.
                        let len = literal_len(self.c, elems);
                        let text = format!("[{len}]{}", self.c.ts(elem));
                        self.array(elem, len, || text);
                    }
                }
            }
        }
        true
    }

    // ---- types

    fn check(&mut self, t: Ty) {
        if t.is_nil() {
            return;
        }
        let pos = self.pos;
        self.queue.push((Part::Type(t), pos));
        while let Some((part, at)) = self.queue.pop() {
            self.pos = at;
            match part {
                Part::Type(t) => drop(self.size(t)),
                Part::ChanElem(t) => {
                    if self.size(t).is_some_and(|s| s.0 >= 1 << 16) {
                        self.error("channel element type too large (>64kB)".into());
                    }
                }
                Part::Map(key, elem) => {
                    // The oracle misses some of these, depending on the order in which
                    // it computes types.
                    for (t, what) in [(elem, "element"), (key, "key")] {
                        if self.size(t).is_some_and(|s| s.0 >= 1 << 31) {
                            self.error(format!("map {what} type too large"));
                        }
                    }
                }
                Part::Args(t) => {
                    let s = self.c.sig(t).clone();
                    let recv = if s.recv.is_some() { vec![s.recv] } else { vec![] };
                    let fields: Vec<_> = recv.iter().chain(&*s.params).map(|o| self.c.obj_type(*o)).collect();
                    let results: Vec<_> = s.results.iter().map(|o| self.c.obj_type(*o)).collect();
                    if let Some((n, _)) = self.offsets(t, &fields, 0) {
                        self.offsets(t, &results, align_up(n, 8));
                    }
                }
            }
        }
        self.pos = pos;
    }
    fn later(&mut self, part: Part) {
        let pos = self.pos;
        self.queue.push((part, pos));
    }

    fn size(&mut self, t: Ty) -> Option<(i64, i64)> {
        if t.is_nil() {
            return None;
        }
        if let Some(s) = self.done.get(&t) {
            return *s;
        }
        let s = self.compute(t);
        self.done.insert(t, s);
        s
    }

    fn compute(&mut self, t: Ty) -> Option<(i64, i64)> {
        const WORD: i64 = 8;
        match self.c.ty(t).clone() {
            Type::Alias(_) => {
                let t = self.c.unalias(t);
                self.size(t)
            }
            Type::Named(n) => {
                let o = self.c.named_obj(t);
                let obj = self.c.obj(o);
                let ours = obj.pkg == self.c.pkg;
                let pos = if ours { obj.pos } else { self.pos };
                let outer = std::mem::replace(&mut self.pos, pos);
                if ours && n.inst.is_none() && self.checked.insert(t) {
                    for m in n.methods.iter().filter(|m| m.is_some()) {
                        self.later(Part::Type(self.c.obj_type(*m)));
                    }
                }
                let u = self.c.underlying(t);
                let s = self.size(u);
                self.pos = outer;
                s
            }
            Type::Basic(..) => Some((self.c.sizeof(t), self.c.alignof(t))),
            Type::Pointer(e) => {
                self.later(Part::Type(e));
                Some((WORD, WORD))
            }
            Type::Slice(e) => {
                self.later(Part::Type(e));
                Some((3 * WORD, WORD))
            }
            Type::Chan { elem, .. } => {
                self.later(Part::ChanElem(elem));
                Some((WORD, WORD))
            }
            Type::Map { key, elem } => {
                self.later(Part::Map(key, elem));
                Some((WORD, WORD))
            }
            Type::Signature(_) => {
                self.later(Part::Args(t));
                Some((WORD, WORD))
            }
            Type::Interface(i) => {
                i.methods.iter().for_each(|m| self.later(Part::Type(self.c.obj_type(*m))));
                i.embeddeds.iter().for_each(|t| self.later(Part::Type(*t)));
                Some((2 * WORD, WORD))
            }
            Type::Array { len, elem } => {
                let text = self.c.ts(t);
                self.array(elem, len, || text)
            }
            Type::Struct { fields, .. } => {
                let fields: Vec<_> = fields.iter().map(|f| self.c.obj_type(*f)).collect();
                let (mut n, align) = self.offsets(t, &fields, 0)?;
                // A pointer to a final field without size must not point to the next object.
                if n > 0 && self.size(fields[fields.len() - 1])?.0 == 0 {
                    n += 1;
                }
                Some((align_up(n, align), align))
            }
            Type::Tuple(v) => {
                v.iter().for_each(|o| self.later(Part::Type(self.c.obj_type(*o))));
                None
            }
            Type::TypeParam(_) | Type::Union(_) | Type::Nil => None,
        }
    }

    fn array(&mut self, elem: Ty, len: i64, text: impl FnOnce() -> String) -> Option<(i64, i64)> {
        let (size, align) = self.size(elem)?;
        if size != 0 && len > (MAX_WIDTH - 1) / size {
            self.error(format!("type {} larger than address space", text()));
        }
        Some((size.saturating_mul(len), align))
    }

    /// The end of the last of these fields of `t`, and their alignment (`calcStructOffset`).
    fn offsets(&mut self, t: Ty, fields: &[Ty], start: i64) -> Option<(i64, i64)> {
        let (mut n, mut max, mut known) = (start, 1, true);
        for f in fields {
            let Some((size, align)) = self.size(*f) else {
                known = false;
                continue;
            };
            max = max.max(align);
            n = align_up(n, align).saturating_add(size);
            if n >= MAX_WIDTH {
                self.error(format!("type {} too large", self.c.ts(t)));
                n = 8; // small but not zero
            }
        }
        known.then_some((n, max))
    }
}
