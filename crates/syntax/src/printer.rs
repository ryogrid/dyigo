//! Port of the expression part of printer.go: `syntax.String`, the short form used
//! in messages, where bodies of functions and composite literals appear as "…".

use crate::ast::*;
use crate::scanner::{quote, quote_char};
use std::fmt::Write;

/// Supplies the source text of a literal, which the tree does not keep for
/// strings, characters and malformed literals.
pub type LitText<'a> = &'a dyn Fn(&Expr) -> Option<String>;

/// `syntax.String(e)`.
pub fn expr_string(e: &Expr, lit: LitText) -> String {
    let mut p = Printer { out: String::new(), lit };
    p.expr(e);
    p.out
}

pub fn list_string(list: &[Expr], lit: LitText) -> String {
    let mut p = Printer { out: String::new(), lit };
    p.list(list);
    p.out
}

impl UnOp {
    pub fn text(self) -> &'static str {
        match self {
            UnOp::Neg => "-", UnOp::Plus => "+", UnOp::Not => "!", UnOp::Compl => "^", UnOp::Addr => "&",
            UnOp::Recv => "<-", UnOp::Tilde => "~",
        }
    }
}

struct Printer<'a> {
    out: String,
    lit: LitText<'a>,
}

impl Printer<'_> {
    fn list(&mut self, v: &[Expr]) {
        for (i, e) in v.iter().enumerate() {
            if i > 0 {
                self.out.push_str(", ");
            }
            self.expr(e);
        }
    }

    fn lit(&mut self, e: &Expr, default: String) {
        let s = (self.lit)(e).unwrap_or(default);
        self.out.push_str(&s);
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Bad => self.lit(e, "<bad expr>".into()),
            ExprKind::Ident(n) => self.out.push_str(n),
            ExprKind::Int(s) | ExprKind::Float(s) => self.out.push_str(s),
            ExprKind::Imag(s) => {
                self.out.push_str(s);
                self.out.push('i');
            }
            ExprKind::Char(c) => self.lit(e, quote_char(char::from_u32(*c).unwrap_or('\u{fffd}'))),
            ExprKind::Str(s) => self.lit(e, quote(s)),
            ExprKind::CompositeLit { ty, elems } => {
                if let Some(t) = ty {
                    self.expr(t);
                }
                self.out.push_str(if elems.is_empty() { "{}" } else { "{…}" });
            }
            ExprKind::FuncLit { sig, body } => {
                self.out.push_str("func");
                self.signature(sig);
                self.out.push_str(if body.stmts.is_empty() { " {}" } else { " {…}" });
            }
            ExprKind::Paren(x) => {
                self.out.push('(');
                self.expr(x);
                self.out.push(')');
            }
            ExprKind::Selector(x, s) => {
                self.expr(x);
                self.out.push('.');
                self.out.push_str(&s.name);
            }
            ExprKind::Index(x, args) => {
                self.expr(x);
                self.out.push('[');
                self.list(args);
                self.out.push(']');
            }
            ExprKind::Slice(x, [lo, hi, max]) => {
                self.expr(x);
                self.out.push('[');
                for (i, part) in [lo, hi, max].into_iter().enumerate() {
                    if i == 1 || (i == 2 && part.is_some()) {
                        self.out.push(':');
                    }
                    if let Some(p) = part {
                        self.expr(p);
                    }
                }
                self.out.push(']');
            }
            ExprKind::TypeAssert(x, t) => {
                self.expr(x);
                self.out.push_str(".(");
                match t {
                    Some(t) => self.expr(t),
                    None => self.out.push_str("type"),
                }
                self.out.push(')');
            }
            ExprKind::Call { fun, args, spread } => {
                self.expr(fun);
                self.out.push('(');
                self.list(args);
                self.out.push_str(if *spread { "...)" } else { ")" });
            }
            ExprKind::Star(x) => {
                self.out.push('*');
                self.expr(x);
            }
            ExprKind::Unary(op, x) => {
                self.out.push_str(op.text());
                self.expr(x);
            }
            ExprKind::Binary(op, x, y) => {
                self.expr(x);
                let _ = write!(self.out, " {} ", op.text());
                self.expr(y);
            }
            ExprKind::ArrayType(len, t) => {
                self.out.push('[');
                match len {
                    ArrayLen::Expr(n) => self.expr(n),
                    ArrayLen::Auto => self.out.push_str("..."),
                }
                self.out.push(']');
                self.expr(t);
            }
            ExprKind::SliceType(t) => {
                self.out.push_str("[]");
                self.expr(t);
            }
            ExprKind::StructType(fields) => self.struct_type(fields),
            ExprKind::FuncType(sig) => {
                self.out.push_str("func");
                self.signature(sig);
            }
            ExprKind::InterfaceType(elems) => {
                self.out.push_str("interface{");
                for (i, m) in elems.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str("; ");
                    }
                    match m {
                        InterfaceElem::Method(n, sig) => {
                            self.out.push_str(&n.name);
                            self.signature(sig);
                        }
                        InterfaceElem::Embedded(t) => self.expr(t),
                    }
                }
                self.out.push('}');
            }
            ExprKind::MapType(k, v) => {
                self.out.push_str("map[");
                self.expr(k);
                self.out.push(']');
                self.expr(v);
            }
            ExprKind::ChanType(dir, t) => {
                self.out.push_str(match dir {
                    ChanDir::Both => "chan ",
                    ChanDir::Send => "chan<- ",
                    ChanDir::Recv => "<-chan ",
                });
                // chan (<-chan T) is not chan<- chan T.
                let paren = *dir == ChanDir::Both && matches!(t.kind, ExprKind::ChanType(ChanDir::Recv, _));
                if paren {
                    self.out.push('(');
                }
                self.expr(t);
                if paren {
                    self.out.push(')');
                }
            }
        }
    }

    /// Consecutive fields that share a type are grouped.
    fn struct_type(&mut self, fields: &[Field]) {
        self.out.push_str("struct{");
        let mut groups = 0;
        for g in fields.chunk_by(|a, b| !a.embedded && !b.embedded && a.ty.id == b.ty.id) {
            if groups > 0 {
                self.out.push_str("; ");
            }
            groups += 1;
            if !g[0].embedded {
                self.out.push_str(&g.iter().map(|f| f.name.name.as_str()).collect::<Vec<_>>().join(", "));
                self.out.push(' ');
            }
            self.expr(&g[0].ty);
            if let Some(t) = &g[0].tag {
                // The tree has only the value; use the usual notation for it.
                let raw = std::str::from_utf8(t).ok().filter(|s| s.contains('"') && !s.contains(['`', '\n', '\r']));
                let _ = match raw {
                    Some(s) => write!(self.out, " `{s}`"),
                    None => write!(self.out, " {}", quote(t)),
                };
            }
        }
        self.out.push('}');
    }

    fn signature(&mut self, sig: &FuncType) {
        self.params(&sig.params, sig.variadic);
        match &sig.results[..] {
            [] => {}
            [Param { name: None, ty }] => {
                self.out.push(' ');
                self.expr(ty);
            }
            r => {
                self.out.push(' ');
                self.params(r, false);
            }
        }
    }

    fn params(&mut self, list: &[Param], variadic: bool) {
        self.out.push('(');
        for (i, p) in list.iter().enumerate() {
            if i > 0 {
                self.out.push_str(", ");
            }
            if let Some(n) = &p.name {
                self.out.push_str(&n.name);
                let dots = variadic && i + 2 == list.len();
                if list.get(i + 1).is_some_and(|q| !dots && q.name.is_some() && q.ty.id == p.ty.id) {
                    continue; // The type follows later.
                }
                self.out.push(' ');
            }
            if variadic && i + 1 == list.len() {
                self.out.push_str("...");
            }
            self.expr(&p.ty);
        }
        self.out.push(')');
    }
}
