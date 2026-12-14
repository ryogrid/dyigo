//! Expressions in error messages. Port of the ShortForm of syntax/printer.go:
//! on one line, with non-empty function bodies and composite literals elided.
//!
//! The syntax tree does not keep the source text of character and string
//! literals; they are printed in canonical form.

use crate::constant::{quote_bytes, quote_rune};
use crate::types::*;
use dyigo_syntax::ast::*;

impl Checker {
    /// `ExprString`
    pub fn es(&self, e: E) -> String {
        expr_string(e)
    }
}

pub fn expr_string(e: &Expr) -> String {
    let mut p = Printer::default();
    p.expr(e);
    p.buf
}

#[derive(Default)]
struct Printer {
    buf: String,
}

impl Printer {
    fn s(&mut self, s: &str) {
        self.buf.push_str(s);
    }

    /// Prints the items separated by `sep`.
    fn list<'a, T: 'a>(&mut self, items: impl IntoIterator<Item = &'a T>, sep: &str, mut f: impl FnMut(&mut Printer, &'a T)) {
        for (i, x) in items.into_iter().enumerate() {
            if i > 0 {
                self.s(sep);
            }
            f(self, x);
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Bad => self.s("<bad expr>"),
            ExprKind::Ident(s) | ExprKind::Int(s) | ExprKind::Float(s) => self.s(s),
            ExprKind::Imag(s) => {
                // The scanner drops the suffix.
                self.s(s);
                self.s("i");
            }
            ExprKind::Char(c) => self.s(&quote_rune(*c)),
            ExprKind::Str(s) => self.s(&quote_bytes(s)),
            ExprKind::CompositeLit { ty, elems } => {
                if let Some(t) = ty {
                    self.expr(t);
                }
                self.s(if elems.is_empty() { "{}" } else { "{…}" });
            }
            ExprKind::FuncLit { sig, body } => {
                self.s("func");
                self.signature(sig);
                self.s(if body.stmts.is_empty() { " {}" } else { " {…}" });
            }
            ExprKind::Paren(x) => {
                self.s("(");
                self.expr(x);
                self.s(")");
            }
            ExprKind::Selector(x, sel) => {
                self.expr(x);
                self.s(".");
                self.s(&sel.name);
            }
            ExprKind::Index(x, index) => {
                self.expr(x);
                self.s("[");
                self.list(index, ", ", |p, x| p.expr(x));
                self.s("]");
            }
            ExprKind::Slice(x, [i, j, k]) => {
                self.expr(x);
                self.s("[");
                if let Some(i) = i {
                    self.expr(i);
                }
                self.s(":");
                if let Some(j) = j {
                    self.expr(j);
                }
                if let Some(k) = k {
                    self.s(":");
                    self.expr(k);
                }
                self.s("]");
            }
            ExprKind::TypeAssert(x, t) => {
                self.expr(x);
                self.s(".(");
                match t {
                    Some(t) => self.expr(t),
                    None => self.s("type"),
                }
                self.s(")");
            }
            ExprKind::Call { fun, args, spread } => {
                self.expr(fun);
                self.s("(");
                self.list(args, ", ", |p, x| p.expr(x));
                self.s(if *spread { "...)" } else { ")" });
            }
            ExprKind::Star(x) => {
                self.s("*");
                self.expr(x);
            }
            ExprKind::Unary(op, x) => {
                self.s(unop_text(*op));
                self.expr(x);
            }
            ExprKind::Binary(op, x, y) => {
                self.expr(x);
                self.s(" ");
                self.s(op.text());
                self.s(" ");
                self.expr(y);
            }
            ExprKind::ArrayType(len, elem) => {
                self.s("[");
                match len {
                    ArrayLen::Expr(n) => self.expr(n),
                    ArrayLen::Auto => self.s("..."),
                }
                self.s("]");
                self.expr(elem);
            }
            ExprKind::SliceType(elem) => {
                self.s("[]");
                self.expr(elem);
            }
            ExprKind::StructType(fields) => {
                self.s("struct{");
                self.fields(fields);
                self.s("}");
            }
            ExprKind::FuncType(sig) => {
                self.s("func");
                self.signature(sig);
            }
            ExprKind::InterfaceType(elems) => {
                self.s("interface{");
                self.list(elems, "; ", |p, m| match m {
                    InterfaceElem::Method(name, sig) => {
                        p.s(&name.name);
                        p.signature(sig);
                    }
                    InterfaceElem::Embedded(t) => p.expr(t),
                });
                self.s("}");
            }
            ExprKind::MapType(key, elem) => {
                self.s("map[");
                self.expr(key);
                self.s("]");
                self.expr(elem);
            }
            ExprKind::ChanType(dir, elem) => {
                self.s(match dir {
                    ChanDir::Both => "chan ",
                    ChanDir::Send => "chan<- ",
                    ChanDir::Recv => "<-chan ",
                });
                // Don't print chan (<-chan T) as chan <-chan T.
                let parens = *dir == ChanDir::Both && matches!(elem.kind, ExprKind::ChanType(ChanDir::Recv, _));
                if parens {
                    self.s("(");
                }
                self.expr(elem);
                if parens {
                    self.s(")");
                }
            }
        }
    }

    /// Fields declared together share their type expression.
    fn fields(&mut self, fields: &[Field]) {
        let groups = fields.chunk_by(|a, b| !a.embedded && !b.embedded && a.ty.id == b.ty.id);
        for (i, group) in groups.enumerate() {
            if i > 0 {
                self.s("; ");
            }
            if !group[0].embedded {
                self.list(group, ", ", |p, f| p.s(&f.name.name));
                self.s(" ");
            }
            self.expr(&group[0].ty);
            if let Some(tag) = &group[0].tag {
                self.s(" ");
                // Tags are conventionally raw strings.
                match std::str::from_utf8(tag) {
                    Ok(t) if t.contains('"') && !t.contains('`') => self.s(&format!("`{t}`")),
                    _ => self.s(&quote_bytes(tag)),
                }
            }
        }
    }

    fn signature(&mut self, sig: &FuncType) {
        self.params(&sig.params, sig.variadic);
        match &sig.results[..] {
            [] => {}
            [Param { name: None, ty }] => {
                self.s(" ");
                self.expr(ty);
            }
            list => {
                self.s(" ");
                self.params(list, false);
            }
        }
    }

    fn params(&mut self, list: &[Param], variadic: bool) {
        self.s("(");
        for (i, f) in list.iter().enumerate() {
            if i > 0 {
                self.s(", ");
            }
            if let Some(name) = &f.name {
                self.s(&name.name);
                // No need to print the type if it is that of the next parameter.
                if list.get(i + 1).is_some_and(|next| next.name.is_some() && next.ty.id == f.ty.id) {
                    continue;
                }
                self.s(" ");
            }
            if variadic && i == list.len() - 1 {
                self.s("...");
            }
            self.expr(&f.ty);
        }
        self.s(")");
    }
}

pub fn unop_text(op: UnOp) -> &'static str {
    match op {
        UnOp::Neg => "-",
        UnOp::Plus => "+",
        UnOp::Not => "!",
        UnOp::Compl => "^",
        UnOp::Addr => "&",
        UnOp::Recv => "<-",
        UnOp::Tilde => "~",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(src: &str) -> String {
        let text = format!("package p; var _ = {src}\n");
        let file = dyigo_syntax::parser::parse_file(text.as_bytes(), 0, &mut 1).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        match &file.decls[0] {
            Decl::Var(v) => expr_string(&v.values[0]),
            d => panic!("{d:?}"),
        }
    }

    #[test]
    fn short_form() {
        for src in [
            "x", "0x1_0p-3", "1_0i", "'a'", "'\\n'", "\"a\\tb\\x00\"", "a.b.c", "f(x, y...)", "a[i]", "g[int, string]", "a[:]", "a[1:]", "a[1:2:3]",
            "x.(T)", "-x", "&x", "<-c", "^1", "!b", "*p", "a + b * c", "(a + b) << 2", "T{}", "[]int{…}", "[...]int{…}", "func() {}",
            "func(a, b int, c ...string) (x, y int) {…}", "func(int) error {…}", "map[string]int{…}",
            "(chan (<-chan int))(nil)", "(chan<- int)(nil)", "(<-chan int)(nil)",
            "struct{a, b int; *T; c int \"t\"}{}", "struct{a int `k:\"v\"`}{}",
            "(interface{m(x int) int; ~int | string; E})(nil)", "struct{}{}", "[4]int{}",
        ] {
            let input = if src.contains("func") { src.replace('…', "return") } else { src.replace('…', "1, 2") };
            assert_eq!(roundtrip(&input), src);
        }
    }
}
