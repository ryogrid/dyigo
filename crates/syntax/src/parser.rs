//! Port of parser.go: a recursive-descent parser that reports all errors and
//! resumes after them.

use crate::ast::*;
use crate::line;
use crate::printer::list_string;
use crate::scanner::{quote, unquote, unquote_char, Comments, Event, LitKind, Op, Scanner, Tok};
use crate::{constraint, Error, Pos};

/// Parses one file. `base` is the result of `SourceMap::add`; `next_id` supplies
/// expression ids and is advanced. Errors are in the order of their detection. If
/// the package clause is wrong the file is empty, otherwise it contains what could
/// be parsed, with `ExprKind::Bad` in place of missing or malformed expressions.
pub fn parse(src: &[u8], base: Pos, next_id: &mut ExprId) -> (File, Vec<Error>) {
    let mut p = Parser {
        s: Scanner::new(src, base, Comments::Directives), src, base, next_id, errors: vec![], check_errors: vec![],
        top: true, go_version: String::new(), directives: vec![], pragmas: vec![], pending: vec![], broken: vec![], fnest: 0, xnest: 0,
        depth: 0, prev: base,
    };
    p.next();
    p.prev = base;
    let mut f = p.file().unwrap_or_default();
    f.pos = base;
    f.eof = base + src.len() as Pos;
    f.go_version = p.go_version;
    f.directives = p.directives;
    f.pragmas = p.pragmas;
    f.check_errors = p.check_errors;
    f.broken_bodies = p.broken;
    (f, p.errors)
}

/// Like `parse`, for callers that stop at the first error.
pub fn parse_file(src: &[u8], base: Pos, next_id: &mut ExprId) -> Result<File, Error> {
    let (f, errors) = parse(src, base, next_id);
    match errors.into_iter().chain(f.check_errors.iter().cloned()).next() {
        Some(e) => Err(e),
        None => Ok(f),
    }
}

pub fn unparen(mut e: &Expr) -> &Expr {
    while let ExprKind::Paren(x) = &e.kind {
        e = x;
    }
    e
}
fn into_unparen(mut e: Expr) -> Expr {
    while let ExprKind::Paren(x) = e.kind {
        e = *x;
    }
    e
}

/// The text of literal `e`, which is at offset `off`. `None` for other expressions.
pub(crate) fn literal_text(src: &[u8], off: usize, e: &Expr) -> Option<String> {
    let mut s = Scanner::new(src.get(off..)?, 0, Comments::Directives);
    s.next();
    let is_lit = s.tok == Tok::Literal && (s.bad || !matches!(e.kind, ExprKind::Bad));
    is_lit.then(|| String::from_utf8_lossy(s.lit()).into_owned())
}

/// Nesting beyond this is rejected to protect the stack.
const MAX_DEPTH: u32 = 1000;

struct Parser<'a> {
    s: Scanner<'a>,
    src: &'a [u8],
    base: Pos,
    next_id: &'a mut ExprId,
    errors: Vec<Error>,
    check_errors: Vec<Error>,
    /// Before the package clause.
    top: bool,
    go_version: String,
    directives: Vec<Directive>,
    pragmas: Vec<Pragma>,
    /// Indices of pragmas that no declaration has accepted yet.
    pending: Vec<usize>,
    /// Function bodies with errors, see `File::broken_bodies`.
    broken: Vec<Pos>,
    /// Function nesting.
    fnest: u32,
    /// Negative inside control clause headers, where `T {` opens the block.
    xnest: i32,
    depth: u32,
    /// Position of the token before the current one.
    prev: Pos,
}

/// A parameter being parsed: a name, a type, or both.
#[derive(Clone)]
struct Par {
    name: Option<Ident>,
    ty: Option<Expr>,
    /// Position of `...` before the type.
    dots: Option<Pos>,
}

enum ArrayOrTArgs {
    Type(Expr),
    TArgs(Vec<Expr>),
}

enum Simple {
    Stmt(Stmt),
    Range { lhs: Vec<Expr>, define: bool, x: Expr },
    /// `x := y.(type)`
    Guard(Pos, Ident, Expr),
}

#[derive(Default)]
struct Header {
    init: Option<Simple>,
    cond: Option<Expr>,
    /// The variable of a type switch.
    bind: Option<Ident>,
    post: Option<Box<Stmt>>,
}

const fn set(toks: &[Tok]) -> u64 {
    let (mut s, mut i) = (0, 0);
    while i < toks.len() {
        s |= 1 << toks[i] as u8;
        i += 1;
    }
    s
}

/// Keywords that start a statement: good points to resume after an error.
const STOPSET: u64 = set(&[
    Tok::Break, Tok::Const, Tok::Continue, Tok::Defer, Tok::Fallthrough, Tok::For, Tok::Go, Tok::Goto, Tok::If,
    Tok::Return, Tok::Select, Tok::Switch, Tok::Type, Tok::Var,
]);

fn tokstring(t: Tok) -> String {
    match t {
        Tok::Comma => "comma".into(),
        Tok::Semi => "semicolon or newline".into(),
        t if t.is_keyword() => format!("keyword {}", t.text()),
        t => t.text().into(),
    }
}

fn binop(op: Op) -> BinOp {
    match op {
        Op::Add => BinOp::Add, Op::Sub => BinOp::Sub, Op::Mul => BinOp::Mul, Op::Div => BinOp::Div, Op::Rem => BinOp::Rem,
        Op::And => BinOp::And, Op::Or => BinOp::Or, Op::Xor => BinOp::Xor, Op::AndNot => BinOp::AndNot,
        Op::Shl => BinOp::Shl, Op::Shr => BinOp::Shr, Op::AndAnd => BinOp::LAnd, Op::OrOr => BinOp::LOr,
        Op::Eql => BinOp::Eq, Op::Neq => BinOp::Ne, Op::Lss => BinOp::Lt, Op::Leq => BinOp::Le, Op::Gtr => BinOp::Gt,
        Op::Geq => BinOp::Ge,
        Op::Not | Op::Tilde => unreachable!("unary operator"),
    }
}

fn name_expr(id: &mut ExprId, n: Ident) -> Expr {
    *id += 1;
    Expr { id: *id - 1, pos: n.pos, op: n.pos, end: n.pos, kind: ExprKind::Ident(n.name) }
}

impl Parser<'_> {
    // ---- tokens

    fn next(&mut self) {
        self.prev = self.s.pos();
        self.s.next();
        if !self.s.events.is_empty() {
            for e in std::mem::take(&mut self.s.events) {
                match e {
                    Event::Error(pos, msg) => self.error_at(pos, msg),
                    Event::Comment { start, len, blank } => self.directive(start, len, blank),
                }
            }
        }
    }
    fn tok(&self) -> Tok {
        self.s.tok
    }
    fn is_op(&self, op: Op) -> bool {
        self.s.tok == Tok::Operator && self.s.op == op
    }
    fn pos(&self) -> Pos {
        self.s.pos()
    }
    fn got(&mut self, t: Tok) -> bool {
        let g = self.tok() == t;
        if g {
            self.next();
        }
        g
    }
    fn want(&mut self, t: Tok) {
        if !self.got(t) {
            self.syntax_error(&format!("expected {}", tokstring(t)));
            self.advance(&[]);
        }
    }
    /// Accepts `=`, and also `:=` after a complaint.
    fn got_assign(&mut self) -> bool {
        if self.tok() == Tok::Define {
            self.syntax_error("expected =");
        }
        let g = matches!(self.tok(), Tok::Define | Tok::Assign);
        if g {
            self.next();
        }
        g
    }

    fn directive(&mut self, start: usize, len: usize, blank: bool) {
        let pos = self.base + start as Pos;
        let raw = &self.src[start..start + len];
        let text = String::from_utf8_lossy(raw).trim_end().to_string();
        if let Some((off, msg)) = line::check(self.src, start, len) {
            self.error_at(self.base + off as Pos, msg);
        }
        if text.starts_with("//go:") {
            if self.top && text.starts_with("//go:build") {
                if let Some(x) = constraint::parse(&text) {
                    self.go_version = x.go_version();
                }
            }
            self.pending.push(self.pragmas.len());
            self.pragmas.push(Pragma { pos: pos + 2, text: text[2..].into(), blank, owner: None });
        }
        if text.starts_with("//") {
            self.directives.push(Directive { pos, text });
        }
    }
    /// Gives the pragmas seen so far to the declaration at `pos`.
    fn take_pragma(&mut self, pos: Pos) {
        for i in self.pending.drain(..) {
            self.pragmas[i].owner = Some(pos);
        }
    }
    /// Marks the pragmas seen so far as misplaced.
    fn clear_pragma(&mut self) {
        self.pending.clear();
    }

    // ---- errors

    fn error_at(&mut self, pos: Pos, msg: impl Into<String>) {
        self.errors.push(Error { pos, msg: msg.into() });
    }
    fn error(&mut self, msg: &str) {
        self.error_at(self.pos(), msg);
    }
    fn syntax_error(&mut self, msg: &str) {
        self.syntax_error_at(self.pos(), msg);
    }
    /// Messages that begin with "in", "at", "after" or "expected" are preceded by
    /// a description of the current token.
    fn syntax_error_at(&mut self, pos: Pos, msg: &str) {
        if self.tok() == Tok::Eof && !self.errors.is_empty() {
            return; // Only a consequence of earlier errors.
        }
        let sep = if ["in ", "at ", "after "].iter().any(|p| msg.starts_with(p)) {
            " "
        } else if msg.starts_with("expected ") {
            ", "
        } else {
            return self.error_at(pos, format!("syntax error: {msg}"));
        };
        let lit = || String::from_utf8_lossy(self.s.lit()).into_owned();
        let tok = match self.tok() {
            Tok::Name => format!("name {}", lit()),
            Tok::Semi => self.s.semi().into(),
            Tok::Literal => format!("literal {}", lit()),
            Tok::Operator => self.s.op.text().into(),
            Tok::AssignOp => format!("{}=", self.s.op.text()),
            Tok::IncOp => self.s.op.text().repeat(2),
            t => tokstring(t),
        };
        self.error_at(pos, format!("syntax error: unexpected {tok}{sep}{msg}"));
    }

    /// Skips to a token of the list, or inside functions to the start of a
    /// statement. With an empty list skips one token to ensure progress.
    fn advance(&mut self, follow: &[Tok]) {
        let mut stop = set(&[Tok::Eof]) | set(follow);
        if !follow.is_empty() && self.fnest > 0 {
            stop |= STOPSET;
        }
        while stop & (1 << self.tok() as u8) == 0 {
            self.next();
            if follow.is_empty() {
                break;
            }
        }
    }

    /// Runs `f` one level deeper, or ends the file if that is too deep.
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.depth += 1;
        if self.depth == MAX_DEPTH {
            self.syntax_error("exceeded maximum nesting depth");
            self.s.stop();
        }
        let r = f(self);
        self.depth -= 1;
        r
    }

    // ---- nodes

    fn mk(&mut self, pos: Pos, kind: ExprKind) -> Expr {
        let id = *self.next_id;
        *self.next_id += 1;
        Expr { id, pos, op: pos, end: self.prev.max(pos), kind }
    }
    /// A primary expression with its operator at `op`.
    fn mk_primary(&mut self, pos: Pos, op: Pos, kind: ExprKind) -> Expr {
        Expr { op, ..self.mk(pos, kind) }
    }
    fn name_expr(&mut self, n: Ident) -> Expr {
        name_expr(self.next_id, n)
    }
    fn bad(&mut self) -> Expr {
        let pos = self.pos();
        self.bad_at(pos)
    }
    fn bad_at(&mut self, pos: Pos) -> Expr {
        let mut e = self.mk(pos, ExprKind::Bad);
        e.end = pos;
        e
    }
    /// `syntax.String` of the expressions.
    fn string(&self, list: &[Expr]) -> String {
        list_string(list, &|e| literal_text(self.src, (e.pos - self.base) as usize, e))
    }

    // ---- files

    fn file(&mut self) -> Option<File> {
        self.top = false;
        if !self.got(Tok::Package) {
            self.syntax_error("package statement must be first");
            return None;
        }
        self.take_pragma(self.pos());
        let mut f = File { package: self.name(), ..File::default() };
        self.want(Tok::Semi);
        if !self.errors.is_empty() {
            return None;
        }

        const DECLS: &[Tok] = &[Tok::Import, Tok::Const, Tok::Type, Tok::Var, Tok::Func];
        let mut prev = Tok::Import;
        // Imports are accepted anywhere, with a complaint.
        while self.tok() != Tok::Eof {
            if self.tok() == Tok::Import && prev != Tok::Import {
                self.syntax_error("imports must appear before other declarations");
            }
            prev = self.tok();
            match self.tok() {
                Tok::Import => {
                    self.next();
                    self.group(|p, _| p.import_decl(&mut f));
                }
                Tok::Const | Tok::Type | Tok::Var => self.gen_decl(&mut f.decls),
                Tok::Func => {
                    self.next();
                    let d = self.func_decl();
                    f.decls.push(Decl::Func(Box::new(d)));
                }
                t => {
                    if t == Tok::LBrace && matches!(f.decls.last(), Some(Decl::Func(d)) if d.body.is_none()) {
                        // The { of a function on the next line.
                        self.syntax_error("unexpected semicolon or newline before {");
                    } else {
                        self.syntax_error("non-declaration statement outside function body");
                    }
                    self.advance(DECLS);
                    continue;
                }
            }
            // Before the semicolon is consumed, since comments after it may
            // contain pragmas for the next declaration.
            self.clear_pragma();
            if self.tok() != Tok::Eof && !self.got(Tok::Semi) {
                self.syntax_error("after top level declaration");
                self.advance(DECLS);
            }
        }
        self.clear_pragma();
        Some(f)
    }

    // ---- declarations

    /// Parses a possibly empty list of elements separated, and optionally followed,
    /// by `sep`, up to `close`. No more elements are accepted after `f` returns
    /// true. Returns the position of the closing token.
    fn list(&mut self, context: &str, sep: Tok, close: Tok, mut f: impl FnMut(&mut Self) -> bool) -> Pos {
        let mut done = false;
        while self.tok() != Tok::Eof && self.tok() != close && !done {
            done = f(self);
            if !self.got(sep) && self.tok() != close {
                self.syntax_error(&format!("in {context}; possibly missing {} or {}", tokstring(sep), tokstring(close)));
                self.advance(&[Tok::RParen, Tok::RBrack, Tok::RBrace]);
                if self.tok() != close {
                    return self.pos();
                }
            }
        }
        let pos = self.pos();
        self.want(close);
        pos
    }

    /// One spec or a parenthesized group; `f` gets the index in the group.
    fn group(&mut self, mut f: impl FnMut(&mut Self, u32)) {
        if self.tok() != Tok::LParen {
            return f(self, 0);
        }
        self.clear_pragma();
        self.next();
        let mut n = 0;
        self.list("grouped declaration", Tok::Semi, Tok::RParen, |p| {
            f(p, n);
            n += 1;
            false
        });
    }

    fn gen_decl(&mut self, out: &mut Vec<Decl>) {
        let kw = self.tok();
        self.next();
        match kw {
            Tok::Type => self.group(|p, _| out.push(Decl::Type(p.type_decl()))),
            Tok::Var => self.group(|p, _| out.push(Decl::Var(p.var_decl()))),
            _ => {
                let mut prev: Option<(Option<Expr>, Vec<Expr>)> = None;
                self.group(|p, iota| {
                    let mut s = p.const_decl(iota);
                    if s.values.is_empty() && s.ty.is_none() {
                        // Implicit repetition. Ids are renewed because each copy is
                        // checked with its own iota.
                        if let Some((t, v)) = &prev {
                            s.inherited = true;
                            s.ty = t.clone();
                            s.values = v.clone();
                            s.ty.iter_mut().chain(s.values.iter_mut()).for_each(|e| p.renumber(e));
                        }
                    } else {
                        prev = Some((s.ty.clone(), s.values.clone()));
                    }
                    out.push(Decl::Const(s));
                })
            }
        }
    }

    fn renumber(&mut self, e: &mut Expr) {
        e.id = *self.next_id;
        *self.next_id += 1;
        match &mut e.kind {
            ExprKind::Paren(x) | ExprKind::Selector(x, _) | ExprKind::Star(x) | ExprKind::Unary(_, x) => self.renumber(x),
            ExprKind::Binary(_, x, y) => {
                self.renumber(x);
                self.renumber(y);
            }
            ExprKind::Index(x, v) => {
                self.renumber(x);
                v.iter_mut().for_each(|e| self.renumber(e));
            }
            ExprKind::Call { fun, args, .. } => {
                self.renumber(fun);
                args.iter_mut().for_each(|e| self.renumber(e));
            }
            // Other forms are not constant, except types inside len() or
            // conversions, which do not depend on iota.
            _ => {}
        }
    }

    fn import_decl(&mut self, f: &mut File) {
        let pos = self.pos();
        self.take_pragma(pos);
        let name = match self.tok() {
            Tok::Name => Some(self.name()),
            Tok::Dot => {
                self.next();
                Some(Ident { pos, name: ".".into() })
            }
            _ => None,
        };
        let path_pos = self.pos();
        match self.literal() {
            None => {
                self.syntax_error("missing import path");
                self.advance(&[Tok::Semi, Tok::RParen]);
            }
            Some(Expr { kind: ExprKind::Str(s), .. }) => {
                f.imports.push(Import { pos, name, path: String::from_utf8_lossy(&s).into_owned() });
                f.import_paths.push(path_pos);
            }
            Some(Expr { kind: ExprKind::Bad, .. }) => {}
            Some(_) => self.syntax_error_at(path_pos, "import path must be a string"),
        }
    }

    fn const_decl(&mut self, iota: u32) -> ValueSpec {
        let pos = self.pos();
        self.take_pragma(pos);
        let names = self.name_list(None);
        let (mut ty, mut values) = (None, vec![]);
        if !matches!(self.tok(), Tok::Eof | Tok::Semi | Tok::RParen) {
            ty = self.type_or_nil();
            if self.got_assign() {
                values = self.expr_list();
            }
        }
        ValueSpec { pos, names, ty, values, iota, inherited: false }
    }

    fn var_decl(&mut self) -> ValueSpec {
        let pos = self.pos();
        self.take_pragma(pos);
        let names = self.name_list(None);
        let (mut ty, mut values) = (None, vec![]);
        if self.got_assign() {
            values = self.expr_list();
        } else {
            ty = Some(self.ty());
            if self.got_assign() {
                values = self.expr_list();
            }
        }
        ValueSpec { pos, names, ty, values, iota: 0, inherited: false }
    }

    fn type_decl(&mut self) -> TypeSpec {
        self.take_pragma(self.pos());
        let name = self.name();
        let (mut tparams, mut alias) = (vec![], false);
        let pos = self.pos();
        let ty = if self.got(Tok::LBrack) {
            match self.tok() {
                Tok::Name => {
                    // An array length or the first type parameter: parse an expression
                    // and look at it. Index expressions cannot be array lengths, so
                    // after "name [" there must be a constraint like []E.
                    let n = self.name();
                    let mut x = self.name_expr(n);
                    if self.tok() != Tok::LBrack {
                        self.xnest += 1;
                        x = self.pexpr(Some(x), false);
                        x = self.binary_expr(Some(x), 0);
                        self.xnest -= 1;
                    }
                    match extract_name(x, self.tok() == Tok::Comma) {
                        Ok((n, ptype)) if ptype.is_some() || self.tok() != Tok::RBrack => {
                            let list = self.param_list(Some(n), ptype, Tok::RBrack, true, false);
                            tparams = to_tparams(list);
                            alias = self.got_assign();
                            self.type_or_nil()
                        }
                        Ok((n, _)) => {
                            let x = self.name_expr(n);
                            Some(self.array_type(pos, Some(x)))
                        }
                        Err(x) => Some(self.array_type(pos, Some(x))),
                    }
                }
                Tok::RBrack => {
                    self.next();
                    Some(self.slice_type(pos))
                }
                _ => Some(self.array_type(pos, None)),
            }
        } else {
            alias = self.got_assign();
            self.type_or_nil()
        };
        let ty = ty.unwrap_or_else(|| {
            let b = self.bad();
            self.syntax_error("in type declaration");
            self.advance(&[Tok::Semi, Tok::RParen]);
            b
        });
        TypeSpec { name, tparams, alias, ty }
    }

    fn func_decl(&mut self) -> FuncDecl {
        let pos = self.pos();
        self.take_pragma(pos);
        let (mut recv, mut has_recv) = (None, false);
        if self.got(Tok::LParen) {
            has_recv = true;
            let list = self.param_list(None, None, Tok::RParen, false, false);
            match list.len() {
                0 => self.error("method has no receiver"),
                1 => {}
                _ => self.error("method has multiple receivers"),
            }
            recv = to_params(list).0.into_iter().next();
        }
        let (name, tparams, sig);
        if self.tok() == Tok::Name {
            name = self.name();
            (tparams, sig) = self.func_type("");
        } else {
            let pos = self.pos();
            name = Ident { pos, name: "_".into() };
            tparams = vec![];
            sig = FuncType { pos, params: vec![], results: vec![], variadic: false };
            self.syntax_error(if has_recv { "expected name" } else { "expected name or (" });
            self.advance(&[Tok::LBrace, Tok::Semi]);
        }
        let body = if self.tok() == Tok::LBrace { Some(self.func_body()) } else { None };
        FuncDecl { pos, recv, name, tparams, sig, body }
    }

    fn func_body(&mut self) -> Block {
        self.fnest += 1;
        let errors = self.errors.len();
        let b = self.block("");
        if self.errors.len() > errors {
            self.broken.push(b.pos);
        }
        self.fnest -= 1;
        b
    }

    // ---- expressions

    fn expr(&mut self) -> Expr {
        self.binary_expr(None, 0)
    }

    fn binary_expr(&mut self, x: Option<Expr>, prec: u8) -> Expr {
        let mut x = match x {
            Some(x) => x,
            None => self.unary_expr(),
        };
        while matches!(self.tok(), Tok::Operator | Tok::Star) && self.s.op.prec() > prec {
            let (pos, op) = (self.pos(), self.s.op);
            self.next();
            let y = self.binary_expr(None, op.prec());
            x = self.mk(pos, ExprKind::Binary(binop(op), Box::new(x), Box::new(y)));
        }
        x
    }

    fn unary_expr(&mut self) -> Expr {
        self.nested(Self::unary_expr1)
    }
    fn unary_expr1(&mut self) -> Expr {
        let pos = self.pos();
        match self.tok() {
            Tok::Star => {
                self.next();
                let x = self.unary_expr();
                return self.mk(pos, ExprKind::Star(Box::new(x)));
            }
            Tok::Operator => {
                let op = match self.s.op {
                    Op::Add => UnOp::Plus,
                    Op::Sub => UnOp::Neg,
                    Op::Not => UnOp::Not,
                    Op::Xor => UnOp::Compl,
                    Op::Tilde => UnOp::Tilde,
                    Op::And => UnOp::Addr,
                    _ => return self.pexpr(None, true),
                };
                self.next();
                let mut x = self.unary_expr();
                if op == UnOp::Addr {
                    x = into_unparen(x);
                }
                return self.mk(pos, ExprKind::Unary(op, Box::new(x)));
            }
            Tok::Arrow => {}
            _ => return self.pexpr(None, true),
        }

        // A receive operation <-x or a channel type <-chan E. Which one is known only
        // after the operand; in the second case <- must be re-associated:
        // <-(chan E) is (<-chan E), <-(chan<- E) is (<-chan (<-E)).
        self.next();
        let mut x = self.unary_expr();
        if !matches!(x.kind, ExprKind::ChanType(..)) {
            return self.mk(pos, ExprKind::Unary(UnOp::Recv, Box::new(x)));
        }
        let mut t = &mut x;
        let msg = loop {
            if !matches!(t.kind, ExprKind::ChanType(..)) {
                break Some(format!("unexpected {}, expected chan", self.string(std::slice::from_ref(t))));
            }
            let ExprKind::ChanType(dir, elem) = &mut t.kind else { unreachable!() };
            match std::mem::replace(dir, ChanDir::Recv) {
                ChanDir::Both => break None,
                ChanDir::Recv => break Some("unexpected <-, expected chan".to_string()),
                ChanDir::Send => t = elem,
            }
        };
        if let Some(m) = msg {
            self.syntax_error(&m);
        }
        x
    }

    /// The call of a go or defer statement.
    fn call_stmt(&mut self) -> Stmt {
        let (pos, tok) = (self.pos(), self.tok());
        self.next();
        let mut x = self.pexpr(None, self.tok() == Tok::LParen);
        if matches!(x.kind, ExprKind::Paren(_)) {
            self.error_at(x.pos, format!("expression in {} must not be parenthesized", tok.text()));
            x = into_unparen(x);
        }
        Stmt { pos, kind: if tok == Tok::Go { StmtKind::Go(x) } else { StmtKind::Defer(x) } }
    }

    fn literal(&mut self) -> Option<Expr> {
        if self.tok() != Tok::Literal {
            return None;
        }
        let (pos, raw) = (self.pos(), self.s.lit());
        let text = || String::from_utf8_lossy(raw).into_owned();
        let kind = match self.s.kind {
            _ if self.s.bad => ExprKind::Bad,
            LitKind::Int => ExprKind::Int(text()),
            LitKind::Float => ExprKind::Float(text()),
            LitKind::Imag => ExprKind::Imag(text().trim_end_matches('i').into()),
            LitKind::Rune => ExprKind::Char(unquote_char(raw)),
            LitKind::Str => ExprKind::Str(unquote(raw)),
        };
        self.next();
        Some(self.mk(pos, kind))
    }

    fn operand(&mut self, mut keep_parens: bool) -> Expr {
        let pos = self.pos();
        match self.tok() {
            Tok::Name => {
                let n = self.name();
                self.name_expr(n)
            }
            Tok::LParen => {
                self.next();
                self.xnest += 1;
                let x = self.expr();
                self.xnest -= 1;
                self.want(Tok::RParen);
                // Parentheses are not permitted around the type of a composite
                // literal; this may be one.
                keep_parens |= self.tok() == Tok::LBrace;
                if keep_parens { self.mk(pos, ExprKind::Paren(Box::new(x))) } else { x }
            }
            Tok::Func => {
                self.next();
                let (_, sig) = self.func_type("function type");
                if self.tok() == Tok::LBrace {
                    self.xnest += 1;
                    let body = self.func_body();
                    self.xnest -= 1;
                    return self.mk(pos, ExprKind::FuncLit { sig, body });
                }
                self.mk(sig.pos, ExprKind::FuncType(sig))
            }
            Tok::LBrack | Tok::Chan | Tok::Map | Tok::Struct | Tok::Interface => self.ty(),
            _ => match self.literal() {
                Some(x) => x,
                None => {
                    let x = self.bad();
                    self.syntax_error("expected expression");
                    self.advance(&[Tok::RParen, Tok::RBrack, Tok::RBrace]);
                    x
                }
            },
        }
    }

    /// A primary expression; `x` is an operand parsed already.
    fn pexpr(&mut self, x: Option<Expr>, keep_parens: bool) -> Expr {
        let mut x = match x {
            Some(x) => x,
            None => self.operand(keep_parens),
        };
        loop {
            let (pos, start) = (self.pos(), x.pos);
            match self.tok() {
                Tok::Dot => {
                    self.next();
                    match self.tok() {
                        Tok::Name => {
                            let sel = self.name();
                            x = self.mk_primary(start, pos, ExprKind::Selector(Box::new(x), sel));
                        }
                        Tok::LParen => {
                            self.next();
                            let t = if self.got(Tok::Type) { None } else { Some(Box::new(self.ty())) };
                            self.want(Tok::RParen);
                            x = self.mk_primary(start, pos, ExprKind::TypeAssert(Box::new(x), t));
                        }
                        _ => {
                            self.syntax_error("expected name or (");
                            self.advance(&[Tok::Semi, Tok::RParen]);
                        }
                    }
                }
                Tok::LBrack => {
                    self.next();
                    x = self.index_or_slice(pos, x);
                }
                Tok::LParen => {
                    self.next();
                    let (args, spread) = self.arg_list();
                    x = self.mk_primary(start, pos, ExprKind::Call { fun: Box::new(x), args, spread });
                }
                Tok::LBrace => {
                    // Does the brace belong to a composite literal or a block?
                    let t = unparen(&x);
                    let literal = match t.kind {
                        ExprKind::Ident(_) | ExprKind::Selector(..) => self.xnest >= 0,
                        ExprKind::Index(..) => self.xnest >= 0 && !is_value(t),
                        ExprKind::ArrayType(..) | ExprKind::SliceType(_) | ExprKind::StructType(_) | ExprKind::MapType(..) => true,
                        _ => false,
                    };
                    if !literal {
                        return x;
                    }
                    if matches!(x.kind, ExprKind::Paren(_)) {
                        self.syntax_error("cannot parenthesize type in composite literal");
                    }
                    x = self.complit(start, Some(Box::new(x)));
                }
                _ => return x,
            }
        }
    }

    /// After `x[`, which is at `pos`.
    fn index_or_slice(&mut self, pos: Pos, x: Expr) -> Expr {
        let mut parts: [Option<Box<Expr>>; 3] = [None, None, None];
        if self.tok() != Tok::Colon {
            let (mut list, comma) = if self.tok() == Tok::RBrack {
                // Accepted after a complaint.
                self.syntax_error("expected operand");
                (vec![self.bad()], false)
            } else {
                self.type_list(false)
            };
            if comma || self.tok() == Tok::RBrack {
                self.want(Tok::RBrack);
                return self.mk_primary(x.pos, pos, ExprKind::Index(Box::new(x), list));
            }
            parts[0] = list.pop().map(Box::new);
        }
        if !self.got(Tok::Colon) {
            self.syntax_error("expected comma, : or ]");
            self.advance(&[Tok::Comma, Tok::Colon, Tok::RBrack]);
        }
        self.xnest += 1;
        if self.tok() != Tok::Colon && self.tok() != Tok::RBrack {
            parts[1] = Some(Box::new(self.expr()));
        }
        if self.tok() == Tok::Colon {
            if parts[1].is_none() {
                self.error("middle index required in 3-index slice");
                parts[1] = Some(Box::new(self.bad()));
            }
            self.next();
            parts[2] = Some(Box::new(if self.tok() != Tok::RBrack {
                self.expr()
            } else {
                self.error("final index required in 3-index slice");
                self.bad()
            }));
        }
        self.xnest -= 1;
        self.want(Tok::RBrack);
        self.mk(pos, ExprKind::Slice(Box::new(x), parts))
    }

    /// An expression, or a composite literal without type.
    fn element(&mut self) -> Expr {
        if self.tok() == Tok::LBrace {
            let pos = self.pos();
            return self.nested(|p| p.complit(pos, None));
        }
        self.expr()
    }

    fn complit(&mut self, pos: Pos, ty: Option<Box<Expr>>) -> Expr {
        self.xnest += 1;
        self.want(Tok::LBrace);
        let mut elems = vec![];
        self.list("composite literal", Tok::Comma, Tok::RBrace, |p| {
            let mut value = p.element();
            let mut key = None;
            if p.got(Tok::Colon) {
                key = Some(value);
                value = p.element();
            }
            elems.push(Element { key, value });
            false
        });
        self.xnest -= 1;
        self.mk(pos, ExprKind::CompositeLit { ty, elems })
    }

    // ---- types

    fn ty(&mut self) -> Expr {
        self.type_or_nil().unwrap_or_else(|| {
            let b = self.bad();
            self.syntax_error("expected type");
            self.advance(&[Tok::Comma, Tok::Colon, Tok::Semi, Tok::RParen, Tok::RBrack, Tok::RBrace]);
            b
        })
    }

    /// Returns `None` without a message if there is no type.
    fn type_or_nil(&mut self) -> Option<Expr> {
        self.nested(Self::type_or_nil1)
    }
    fn type_or_nil1(&mut self) -> Option<Expr> {
        let pos = self.pos();
        let kind = match self.tok() {
            Tok::Star => {
                self.next();
                ExprKind::Star(Box::new(self.ty()))
            }
            Tok::Arrow => {
                self.next();
                self.want(Tok::Chan);
                ExprKind::ChanType(ChanDir::Recv, self.chan_elem())
            }
            Tok::Func => {
                self.next();
                let (_, sig) = self.func_type("function type");
                return Some(self.mk(sig.pos, ExprKind::FuncType(sig)));
            }
            Tok::LBrack => {
                self.next();
                return Some(if self.got(Tok::RBrack) { self.slice_type(pos) } else { self.array_type(pos, None) });
            }
            Tok::Chan => {
                self.next();
                let dir = if self.got(Tok::Arrow) { ChanDir::Send } else { ChanDir::Both };
                ExprKind::ChanType(dir, self.chan_elem())
            }
            Tok::Map => {
                self.next();
                self.want(Tok::LBrack);
                let k = self.ty();
                self.want(Tok::RBrack);
                ExprKind::MapType(Box::new(k), Box::new(self.ty()))
            }
            Tok::Struct => {
                self.next();
                self.want(Tok::LBrace);
                let mut fields = vec![];
                self.list("struct type", Tok::Semi, Tok::RBrace, |p| {
                    p.field_decl(&mut fields);
                    false
                });
                ExprKind::StructType(fields)
            }
            Tok::Interface => {
                self.next();
                self.want(Tok::LBrace);
                let mut elems = vec![];
                self.list("interface type", Tok::Semi, Tok::RBrace, |p| {
                    let mut e = if p.tok() == Tok::Name {
                        p.method_decl()
                    } else {
                        InterfaceElem::Embedded(p.embedded_term())
                    };
                    if let InterfaceElem::Embedded(t) = e {
                        e = InterfaceElem::Embedded(p.embedded_elem(t));
                    }
                    elems.push(e);
                    false
                });
                ExprKind::InterfaceType(elems)
            }
            Tok::Name => return Some(self.qualified_name(None)),
            Tok::LParen => {
                // The parentheses are not kept.
                self.next();
                let t = self.ty();
                self.want(Tok::RParen);
                return Some(t);
            }
            _ => return None,
        };
        Some(self.mk(pos, kind))
    }

    /// `context` is empty if type parameters are permitted.
    fn func_type(&mut self, context: &str) -> (Vec<TypeParam>, FuncType) {
        let pos = self.pos();
        let mut tparams = vec![];
        if self.got(Tok::LBrack) {
            if !context.is_empty() {
                self.syntax_error_at(pos, &format!("{context} must have no type parameters"));
            }
            if self.tok() == Tok::RBrack {
                self.syntax_error("empty type parameter list");
                self.next();
            } else {
                tparams = to_tparams(self.param_list(None, None, Tok::RBrack, true, false));
            }
        }
        self.want(Tok::LParen);
        let (params, variadic) = to_params(self.param_list(None, None, Tok::RParen, false, true));
        let results = if self.got(Tok::LParen) {
            to_params(self.param_list(None, None, Tok::RParen, false, false)).0
        } else {
            self.type_or_nil().into_iter().map(|ty| Param { name: None, ty }).collect()
        };
        (tparams, FuncType { pos, params, results, variadic })
    }

    /// After `[`, which is at `pos`; `len` is a length parsed already.
    fn array_type(&mut self, pos: Pos, len: Option<Expr>) -> Expr {
        let len = match len {
            Some(x) => ArrayLen::Expr(Box::new(x)),
            None if self.got(Tok::DotDotDot) => ArrayLen::Auto,
            None => {
                self.xnest += 1;
                let x = self.expr();
                self.xnest -= 1;
                ArrayLen::Expr(Box::new(x))
            }
        };
        if self.tok() == Tok::Comma {
            // Unlike in type parameter lists.
            self.syntax_error("unexpected comma; expected ]");
            self.next();
        }
        self.want(Tok::RBrack);
        let t = self.ty();
        self.mk(pos, ExprKind::ArrayType(len, Box::new(t)))
    }
    fn slice_type(&mut self, pos: Pos) -> Expr {
        let t = self.ty();
        self.mk(pos, ExprKind::SliceType(Box::new(t)))
    }
    fn chan_elem(&mut self) -> Box<Expr> {
        Box::new(self.type_or_nil().unwrap_or_else(|| {
            let b = self.bad();
            self.syntax_error("missing channel element type");
            b
        }))
    }

    fn field_decl(&mut self, fields: &mut Vec<Field>) {
        let pos = self.pos();
        match self.tok() {
            Tok::Name => {
                let name = self.name();
                if matches!(self.tok(), Tok::Dot | Tok::Literal | Tok::Semi | Tok::RBrace) {
                    let t = self.qualified_name(Some(name));
                    return self.embedded_field(fields, t);
                }
                let names = self.name_list(Some(name));
                // An embedded instance T[P] or a field T of type [P]E or []E?
                let ty = if names.len() == 1 && self.tok() == Tok::LBrack {
                    match self.array_or_targs() {
                        ArrayOrTArgs::Type(t) => t,
                        ArrayOrTArgs::TArgs(args) => {
                            let t = self.instance(names.into_iter().next().expect("one name"), args);
                            return self.embedded_field(fields, t);
                        }
                    }
                } else {
                    self.ty()
                };
                let tag = self.tag();
                fields.extend(names.into_iter().map(|name| Field { name, ty: ty.clone(), embedded: false, tag: tag.clone() }));
            }
            Tok::Star => {
                self.next();
                let t = if self.tok() == Tok::LParen {
                    self.syntax_error("cannot parenthesize embedded type");
                    self.next();
                    let t = self.qualified_name(None);
                    self.got(Tok::RParen);
                    t
                } else {
                    self.qualified_name(None)
                };
                let t = self.mk(pos, ExprKind::Star(Box::new(t)));
                self.embedded_field(fields, t);
            }
            Tok::LParen => {
                self.syntax_error("cannot parenthesize embedded type");
                self.next();
                let pos = self.pos();
                let star = self.got(Tok::Star);
                let mut t = self.qualified_name(None);
                if star {
                    t = self.mk(pos, ExprKind::Star(Box::new(t)));
                }
                self.got(Tok::RParen);
                self.embedded_field(fields, t);
            }
            _ => {
                self.syntax_error("expected field name or embedded type");
                self.advance(&[Tok::Semi, Tok::RBrace]);
            }
        }
    }
    fn embedded_field(&mut self, fields: &mut Vec<Field>, ty: Expr) {
        let tag = self.tag();
        let name = embedded_name(&ty).unwrap_or(Ident { pos: ty.pos, name: "_".into() });
        fields.push(Field { name, ty, embedded: true, tag });
    }
    fn tag(&mut self) -> Option<Vec<u8>> {
        let raw = self.s.lit();
        let t = self.literal()?;
        match t.kind {
            ExprKind::Str(s) => return Some(s),
            ExprKind::Bad => {}
            _ => {
                let msg = format!("invalid syntax tree: incorrect tag syntax: {}", quote(raw));
                self.check_errors.push(Error { pos: t.pos, msg });
            }
        }
        None
    }

    /// `name[args]`
    fn instance(&mut self, name: Ident, args: Vec<Expr>) -> Expr {
        let x = self.name_expr(name);
        self.mk(x.pos, ExprKind::Index(Box::new(x), args))
    }

    /// After a name: an array or slice type, or type arguments.
    fn array_or_targs(&mut self) -> ArrayOrTArgs {
        let pos = self.pos();
        self.want(Tok::LBrack);
        if self.got(Tok::RBrack) {
            return ArrayOrTArgs::Type(self.slice_type(pos));
        }
        // x [n]E or x[n,], x[n1, n2], ...
        let (mut args, comma) = self.type_list(false);
        self.want(Tok::RBrack);
        if !comma {
            if let Some(elem) = self.type_or_nil() {
                let len = ArrayLen::Expr(Box::new(args.pop().expect("one argument")));
                return ArrayOrTArgs::Type(self.mk(pos, ExprKind::ArrayType(len, Box::new(elem))));
            }
        }
        ArrayOrTArgs::TArgs(args)
    }

    /// A method or an embedded type that starts with a name.
    fn method_decl(&mut self) -> InterfaceElem {
        const CONTEXT: &str = "interface method";
        let name = self.name();
        match self.tok() {
            Tok::LParen => InterfaceElem::Method(name, self.func_type(CONTEXT).1),
            Tok::LBrack => {
                // A generic method m[T C](x T), accepted with a complaint, or an
                // embedded instance T[P1, P2]. Empty lists are treated as absent.
                let pos = self.pos();
                self.next();
                if self.tok() == Tok::RBrack {
                    let pos = self.pos();
                    self.next();
                    if self.tok() == Tok::LParen {
                        self.error_at(pos, "empty type parameter list");
                        return InterfaceElem::Method(name, self.func_type(CONTEXT).1);
                    }
                    self.error_at(pos, "empty type argument list");
                    return InterfaceElem::Embedded(self.name_expr(name));
                }
                // Type arguments look like a parameter list with only types.
                let list = self.param_list(None, None, Tok::RBrack, false, false);
                match list.first() {
                    None if self.tok() == Tok::LParen => InterfaceElem::Method(name, self.func_type(CONTEXT).1),
                    None => InterfaceElem::Embedded(self.name_expr(name)),
                    Some(Par { name: Some(_), .. }) => {
                        let sig = self.func_type(CONTEXT).1;
                        self.error_at(pos, "interface method must have no type parameters");
                        InterfaceElem::Method(name, sig)
                    }
                    _ => {
                        let args = list.into_iter().filter_map(|p| p.ty).collect();
                        InterfaceElem::Embedded(self.instance(name, args))
                    }
                }
            }
            _ => InterfaceElem::Embedded(self.qualified_name(Some(name))),
        }
    }

    /// The rest of a union that starts with `t`.
    fn embedded_elem(&mut self, mut t: Expr) -> Expr {
        while self.is_op(Op::Or) {
            let pos = self.pos();
            self.next();
            let y = self.embedded_term();
            t = self.mk(pos, ExprKind::Binary(BinOp::Or, Box::new(t), Box::new(y)));
        }
        t
    }
    fn embedded_term(&mut self) -> Expr {
        let pos = self.pos();
        if self.is_op(Op::Tilde) {
            self.next();
            let t = self.ty();
            return self.mk(pos, ExprKind::Unary(UnOp::Tilde, Box::new(t)));
        }
        self.type_or_nil().unwrap_or_else(|| {
            let b = self.bad();
            self.syntax_error("expected ~ term or type");
            self.advance(&[Tok::Operator, Tok::Semi, Tok::RParen, Tok::RBrack, Tok::RBrace]);
            b
        })
    }

    /// One entry of a parameter list; `name` was parsed already.
    fn param_decl(&mut self, name: Option<Ident>, follow: Tok) -> Option<Par> {
        // Type sets are permitted in type parameter lists.
        let sets = follow == Tok::RBrack;
        let typed = |name, ty| Some(Par { name, ty: Some(ty), dots: None });
        if name.is_none() && sets && self.is_op(Op::Tilde) {
            let t = self.embedded_term();
            return typed(None, self.embedded_elem(t));
        }

        let mut par = Par { name: None, ty: None, dots: None };
        if self.tok() == Tok::Name || name.is_some() {
            let name = name.unwrap_or_else(|| self.name());
            match self.tok() {
                Tok::LBrack => {
                    // name[args] or name [n]E
                    let (name, mut t) = match self.array_or_targs() {
                        ArrayOrTArgs::Type(t) => (Some(name), t),
                        ArrayOrTArgs::TArgs(args) => (None, self.instance(name, args)),
                    };
                    if sets {
                        t = self.embedded_elem(t);
                    }
                    return typed(name, t);
                }
                Tok::Dot => {
                    let mut t = self.qualified_name(Some(name));
                    if sets {
                        t = self.embedded_elem(t);
                    }
                    return typed(None, t);
                }
                _ if sets && self.is_op(Op::Or) => {
                    let t = self.name_expr(name);
                    return typed(None, self.embedded_elem(t));
                }
                _ => par.name = Some(name),
            }
        }

        let pos = self.pos();
        if self.got(Tok::DotDotDot) {
            par.ty = self.type_or_nil();
            if par.ty.is_some() {
                par.dots = Some(pos);
            } else {
                par.ty = Some(self.bad());
                self.syntax_error("... is missing type");
            }
            return Some(par);
        }
        if sets && self.is_op(Op::Tilde) {
            let t = self.embedded_term();
            par.ty = Some(self.embedded_elem(t));
            return Some(par);
        }
        par.ty = self.type_or_nil();
        if sets {
            par.ty = par.ty.map(|t| self.embedded_elem(t));
        }
        if par.name.is_some() || par.ty.is_some() {
            return Some(par);
        }
        self.syntax_error(&format!("expected {}", tokstring(follow)));
        self.advance(&[Tok::Comma, follow]);
        None
    }

    /// Parses a parameter list after its opening token. `name` and `ty` were parsed
    /// already; `ty` only with `name`. In the result either all or no entries have
    /// names, and all have types. Dots are permitted before the last type if `dots_ok`.
    fn param_list(&mut self, name: Option<Ident>, ty: Option<Expr>, close: Tok, require_names: bool, dots_ok: bool) -> Vec<Par> {
        if ty.is_some() && self.tok() == close {
            self.next();
            return vec![Par { name, ty, dots: None }];
        }
        let (mut name, mut ty) = (name, ty);
        // Entries with name and type, and entries with a type.
        let (mut named, mut typed) = (0, 0);
        let mut list: Vec<Par> = vec![];
        let end = self.list("parameter list", Tok::Comma, close, |p| {
            let par = match ty.take() {
                Some(t) => Some(Par { name: name.take(), ty: Some(t), dots: None }),
                None => p.param_decl(name.take(), close),
            };
            if let Some(par) = par {
                named += (par.name.is_some() && par.ty.is_some()) as usize;
                typed += par.ty.is_some() as usize;
                list.push(par);
            }
            false
        });
        if list.is_empty() {
            return list;
        }

        if named == 0 && !require_names {
            // Names alone are types.
            for p in &mut list {
                if let Some(n) = p.name.take() {
                    p.ty = Some(self.name_expr(n));
                }
            }
        } else if named != list.len() {
            // Some are named, so all must be. Distribute types from right to left.
            let mut err_pos = None; // The leftmost.
            let mut cur: Option<(Expr, Option<Pos>)> = None;
            for p in list.iter_mut().rev() {
                if let Some(t) = &p.ty {
                    cur = Some((t.clone(), p.dots));
                    if p.name.is_none() {
                        let pos = p.dots.unwrap_or(t.start());
                        err_pos = Some(pos);
                        p.name = Some(Ident { pos, name: "_".into() });
                    }
                } else if let Some((t, dots)) = &cur {
                    (p.ty, p.dots) = (Some(t.clone()), *dots);
                } else {
                    let pos = p.name.as_ref().map_or(0, |n| n.pos);
                    err_pos = Some(pos);
                    p.ty = Some(self.bad_at(pos));
                }
            }
            if let Some(mut pos) = err_pos {
                let msg = if named == typed {
                    // Entries at the end have no type.
                    pos = end;
                    if require_names { "missing type constraint" } else { "missing parameter type" }
                } else if !require_names {
                    "missing parameter name"
                } else if list.len() == 1 {
                    "missing type parameter name or invalid array length"
                } else {
                    "missing type parameter name"
                };
                self.syntax_error_at(pos, msg);
            }
        }

        let last = list.len() - 1;
        let mut first = true;
        for (i, p) in list.iter_mut().enumerate() {
            if let (Some(pos), true) = (p.dots, !dots_ok || i < last) {
                if std::mem::replace(&mut first, false) {
                    let msg = if dots_ok { "can only use ... with final parameter" } else { "invalid use of ..." };
                    self.errors.push(Error { pos, msg: msg.into() });
                }
                p.dots = None;
            }
        }
        list
    }

    // ---- statements

    /// `lhs` was parsed already. `keyword` is the one of the enclosing header.
    fn simple_stmt(&mut self, lhs: Option<Vec<Expr>>, keyword: Option<Tok>) -> Simple {
        if keyword == Some(Tok::For) && self.tok() == Tok::Range {
            return self.range_clause(vec![], false);
        }
        let mut lhs = match lhs {
            Some(l) => l,
            None => self.expr_list(),
        };
        let pos = self.pos();
        let kind = match self.tok() {
            Tok::Assign | Tok::Define => {
                let define = self.tok() == Tok::Define;
                self.next();
                if keyword == Some(Tok::For) && self.tok() == Tok::Range {
                    return self.range_clause(lhs, define);
                }
                let mut rhs = self.expr_list();
                if keyword == Some(Tok::Switch) && define {
                    if let ([Expr { pos, kind: ExprKind::Ident(n), .. }], [Expr { kind: ExprKind::TypeAssert(_, None), .. }]) = (&lhs[..], &rhs[..]) {
                        let id = Ident { pos: *pos, name: n.clone() };
                        return Simple::Guard(*pos, id, rhs.remove(0));
                    }
                }
                if define { StmtKind::Define { lhs, rhs } } else { StmtKind::Assign { op: None, lhs, rhs } }
            }
            Tok::AssignOp if lhs.len() == 1 => {
                let op = Some(binop(self.s.op));
                self.next();
                StmtKind::Assign { op, lhs, rhs: vec![self.expr()] }
            }
            Tok::IncOp if lhs.len() == 1 => {
                let inc = self.s.op == Op::Add;
                self.next();
                StmtKind::IncDec(lhs.remove(0), inc)
            }
            Tok::Arrow if lhs.len() == 1 => {
                self.next();
                StmtKind::Send(lhs.remove(0), self.expr())
            }
            _ => {
                if lhs.len() > 1 {
                    self.syntax_error("expected := or = or comma");
                    self.advance(&[Tok::Semi, Tok::RBrace]);
                }
                let x = lhs.remove(0);
                return Simple::Stmt(Stmt { pos: x.pos, kind: StmtKind::Expr(x) });
            }
        };
        Simple::Stmt(Stmt { pos, kind })
    }

    fn range_clause(&mut self, lhs: Vec<Expr>, define: bool) -> Simple {
        self.next();
        Simple::Range { lhs, define, x: self.expr() }
    }

    /// `context` is what precedes the block in messages; empty if the current token
    /// is known to be `{`.
    fn block(&mut self, context: &str) -> Block {
        let pos = self.pos();
        if !self.got(Tok::LBrace) {
            self.syntax_error(&format!("expected {{ after {context}"));
            self.advance(&[Tok::Name, Tok::RBrace]);
            let end = self.pos();
            if self.got(Tok::RBrace) {
                return Block { pos, stmts: vec![], end };
            }
        }
        let stmts = self.stmt_list();
        let end = self.pos();
        self.want(Tok::RBrace);
        Block { pos, stmts, end }
    }

    fn stmt_list(&mut self) -> Vec<Stmt> {
        let mut v = vec![];
        while !matches!(self.tok(), Tok::Eof | Tok::RBrace | Tok::Case | Tok::Default) {
            let s = self.stmt_or_nil();
            self.clear_pragma();
            let Some(s) = s else { break };
            if !matches!(s.kind, StmtKind::Empty) {
                v.push(s);
            }
            if !self.got(Tok::Semi) && self.tok() != Tok::RBrace {
                self.syntax_error("at end of statement");
                self.advance(&[Tok::Semi, Tok::RBrace, Tok::Case, Tok::Default]);
                self.got(Tok::Semi);
            }
        }
        v
    }

    fn stmt_or_nil(&mut self) -> Option<Stmt> {
        self.nested(Self::stmt_or_nil1)
    }
    fn stmt_or_nil1(&mut self) -> Option<Stmt> {
        let (pos, tok) = (self.pos(), self.tok());
        if tok == Tok::Name {
            self.clear_pragma();
            let mut lhs = self.expr_list();
            if self.tok() == Tok::Colon && matches!(lhs[..], [Expr { kind: ExprKind::Ident(_), .. }]) {
                let ExprKind::Ident(name) = lhs.remove(0).kind else { unreachable!() };
                return self.labeled_stmt(Ident { pos, name });
            }
            return Some(self.plain_stmt(Some(lhs)));
        }
        if matches!(tok, Tok::Var | Tok::Const | Tok::Type) {
            let mut d = vec![];
            self.gen_decl(&mut d);
            return Some(Stmt { pos, kind: StmtKind::Decl(d) });
        }
        self.clear_pragma();
        let kind = match tok {
            Tok::LBrace => StmtKind::Block(self.block("")),
            Tok::Operator if !matches!(self.s.op, Op::Add | Op::Sub | Op::And | Op::Xor | Op::Not) => return None,
            Tok::Operator | Tok::Star | Tok::Literal | Tok::Func | Tok::LParen | Tok::LBrack | Tok::Struct | Tok::Map
            | Tok::Chan | Tok::Interface | Tok::Arrow => return Some(self.plain_stmt(None)),
            Tok::For => self.for_stmt(),
            Tok::Switch => self.switch_stmt(),
            Tok::Select => self.select_stmt(),
            Tok::If => self.if_stmt(),
            Tok::Fallthrough => {
                self.next();
                StmtKind::Fallthrough
            }
            Tok::Break | Tok::Continue => {
                self.next();
                let label = if self.tok() == Tok::Name { Some(self.name()) } else { None };
                if tok == Tok::Break { StmtKind::Break(label) } else { StmtKind::Continue(label) }
            }
            Tok::Go | Tok::Defer => return Some(self.call_stmt()),
            Tok::Goto => {
                self.next();
                StmtKind::Goto(self.name())
            }
            Tok::Return => {
                self.next();
                StmtKind::Return(if matches!(self.tok(), Tok::Semi | Tok::RBrace) { vec![] } else { self.expr_list() })
            }
            Tok::Semi => StmtKind::Empty,
            _ => return None,
        };
        Some(Stmt { pos, kind })
    }

    /// A simple statement outside headers.
    fn plain_stmt(&mut self, lhs: Option<Vec<Expr>>) -> Stmt {
        let s = self.simple_stmt(lhs, None);
        self.to_stmt(s)
    }
    fn to_stmt(&mut self, s: Simple) -> Stmt {
        match s {
            Simple::Stmt(s) => s,
            // Not in a place where a type switch guard is valid; the checker reports it.
            Simple::Guard(pos, n, x) => {
                let lhs = vec![self.name_expr(n)];
                Stmt { pos, kind: StmtKind::Define { lhs, rhs: vec![x] } }
            }
            Simple::Range { .. } => unreachable!("range clause outside for header"),
        }
    }

    fn labeled_stmt(&mut self, label: Ident) -> Option<Stmt> {
        let pos = self.pos();
        self.want(Tok::Colon);
        let s = if self.tok() == Tok::RBrace {
            // The semicolon after an empty statement is optional here.
            Some(Stmt { pos: self.pos(), kind: StmtKind::Empty })
        } else {
            self.stmt_or_nil()
        };
        match s {
            Some(s) => Some(Stmt { pos, kind: StmtKind::Labeled(label, Box::new(s)) }),
            None => {
                self.syntax_error_at(pos, "missing statement after label");
                None
            }
        }
    }

    fn header(&mut self, keyword: Tok) -> Header {
        self.want(keyword);
        let mut h = Header::default();
        if self.tok() == Tok::LBrace {
            if keyword == Tok::If {
                self.syntax_error("missing condition in if statement");
                h.cond = Some(self.bad());
            }
            return h;
        }
        let outer = std::mem::replace(&mut self.xnest, -1);
        self.header_clauses(keyword, &mut h);
        self.xnest = outer;
        h
    }

    fn header_clauses(&mut self, keyword: Tok, h: &mut Header) {
        if self.tok() != Tok::Semi {
            if self.got(Tok::Var) {
                self.syntax_error(&format!("var declaration not allowed in {} initializer", keyword.text()));
            }
            h.init = Some(self.simple_stmt(None, Some(keyword)));
            if matches!(h.init, Some(Simple::Range { .. })) {
                return;
            }
        }

        let mut cond = None;
        let mut semi = None;
        if self.tok() == Tok::LBrace {
            cond = h.init.take();
        } else {
            if self.tok() == Tok::Semi {
                semi = Some((self.pos(), self.s.semi()));
                self.next();
            } else {
                // Asking for '{' rather than ';' gives a better message.
                self.want(Tok::LBrace);
                if self.tok() != Tok::LBrace {
                    self.advance(&[Tok::LBrace, Tok::RBrace]);
                }
            }
            if keyword != Tok::For {
                if self.tok() != Tok::LBrace {
                    cond = Some(self.simple_stmt(None, Some(keyword)));
                }
            } else if self.tok() == Tok::LBrace {
                self.syntax_error("expected for loop condition");
            } else {
                if self.tok() != Tok::Semi {
                    cond = Some(self.simple_stmt(None, None));
                }
                self.want(Tok::Semi);
                if self.tok() != Tok::LBrace {
                    let post = self.plain_stmt(None);
                    if matches!(post.kind, StmtKind::Define { .. }) {
                        self.syntax_error_at(post.pos, "cannot declare in post statement of for loop");
                    }
                    h.post = Some(Box::new(post));
                }
            }
        }

        match cond {
            None => {
                if let (Tok::If, Some((pos, lit))) = (keyword, semi) {
                    if lit != "semicolon" {
                        self.syntax_error_at(pos, &format!("unexpected {lit}, expected {{ after if clause"));
                    } else {
                        self.syntax_error_at(pos, "missing condition in if statement");
                    }
                    h.cond = Some(self.bad_at(pos));
                }
            }
            Some(Simple::Stmt(Stmt { kind: StmtKind::Expr(x), .. })) => h.cond = Some(x),
            Some(Simple::Guard(_, n, x)) => {
                h.bind = Some(n);
                h.cond = Some(x);
            }
            Some(Simple::Range { .. }) => unreachable!("range clause as condition"),
            Some(Simple::Stmt(s)) => {
                // Often '=' written for '=='; make that stand out.
                let one = std::slice::from_ref;
                let text = match &s.kind {
                    StmtKind::Assign { op: None, lhs, rhs } => format!("assignment {} = {}", self.emphasize(lhs), self.emphasize(rhs)),
                    StmtKind::Assign { op: Some(op), lhs, rhs } => format!("{} {}= {}", self.string(lhs), op.text(), self.string(rhs)),
                    StmtKind::Define { lhs, rhs } => format!("{} := {}", self.string(lhs), self.string(rhs)),
                    StmtKind::IncDec(x, inc) => format!("{}{}", self.string(one(x)), if *inc { "++" } else { "--" }),
                    StmtKind::Send(c, v) => format!("{} <- {}", self.string(one(c)), self.string(one(v))),
                    _ => unreachable!("not a simple statement"),
                };
                self.syntax_error_at(s.pos, &format!("cannot use {text} as value"));
            }
        }
    }
    /// The text of x, with parentheses if it is a binary expression.
    fn emphasize(&self, x: &[Expr]) -> String {
        match x {
            [Expr { kind: ExprKind::Binary(..), .. }] => format!("({})", self.string(x)),
            _ => self.string(x),
        }
    }

    fn if_stmt(&mut self) -> StmtKind {
        let pos = self.pos();
        let h = self.header(Tok::If);
        let init = h.init.map(|s| Box::new(self.to_stmt(s)));
        let cond = h.cond.unwrap_or_else(|| self.bad_at(pos));
        let then = self.block("if clause");
        let mut els = None;
        if self.got(Tok::Else) {
            let pos = self.pos();
            let kind = match self.tok() {
                Tok::If => Some(self.nested(Self::if_stmt)),
                Tok::LBrace => Some(StmtKind::Block(self.block(""))),
                _ => {
                    self.syntax_error("else must be followed by if or statement block");
                    self.advance(&[Tok::Name, Tok::RBrace]);
                    None
                }
            };
            els = kind.map(|kind| Box::new(Stmt { pos, kind }));
        }
        StmtKind::If { init, cond, then, els }
    }

    fn for_stmt(&mut self) -> StmtKind {
        let h = self.header(Tok::For);
        let body = self.block("for clause");
        match h.init {
            Some(Simple::Range { lhs, define, x }) => {
                let mut it = lhs.into_iter();
                StmtKind::Range { key: it.next(), value: it.next(), extra: it.next(), define, x, body }
            }
            init => {
                let init = init.map(|s| Box::new(self.to_stmt(s)));
                StmtKind::For { init, cond: h.cond, post: h.post, body }
            }
        }
    }

    /// The braces of a switch or select statement; `f` parses a clause.
    fn clauses<T>(&mut self, keyword: &str, mut f: impl FnMut(&mut Self) -> T) -> Vec<T> {
        if !self.got(Tok::LBrace) {
            self.syntax_error(&format!("missing {{ after {keyword} clause"));
            self.advance(&[Tok::Case, Tok::Default, Tok::RBrace]);
        }
        let mut v = vec![];
        while self.tok() != Tok::Eof && self.tok() != Tok::RBrace {
            v.push(f(self));
        }
        self.want(Tok::RBrace);
        v
    }
    /// `f` parses what follows `case`. The result is `None` for `default`.
    fn clause<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (Pos, Option<T>, Vec<Stmt>) {
        let pos = self.pos();
        let mut x = None;
        match self.tok() {
            Tok::Case => {
                self.next();
                x = Some(f(self));
            }
            Tok::Default => self.next(),
            _ => {
                self.syntax_error("expected case or default or }");
                self.advance(&[Tok::Colon, Tok::Case, Tok::Default, Tok::RBrace]);
            }
        }
        self.want(Tok::Colon);
        (pos, x, self.stmt_list())
    }

    fn switch_stmt(&mut self) -> StmtKind {
        let h = self.header(Tok::Switch);
        let init = h.init.map(|s| Box::new(self.to_stmt(s)));
        let cases = self.clauses("switch", |p| {
            let (pos, exprs, body) = p.clause(Self::expr_list);
            CaseClause { pos, exprs, body }
        });
        match h.cond {
            Some(Expr { kind: ExprKind::TypeAssert(x, None), .. }) => StmtKind::TypeSwitch { init, bind: h.bind, x: *x, cases },
            tag => StmtKind::Switch { init, tag, cases },
        }
    }

    fn select_stmt(&mut self) -> StmtKind {
        self.next();
        StmtKind::Select(self.clauses("select", |p| {
            let (pos, comm, body) = p.clause(|p| Box::new(p.plain_stmt(None)));
            CommClause { pos, comm, body }
        }))
    }

    // ---- common productions

    fn arg_list(&mut self) -> (Vec<Expr>, bool) {
        let (mut args, mut spread) = (vec![], false);
        self.xnest += 1;
        self.list("argument list", Tok::Comma, Tok::RParen, |p| {
            args.push(p.expr());
            spread = p.got(Tok::DotDotDot);
            spread
        });
        self.xnest -= 1;
        (args, spread)
    }

    fn name(&mut self) -> Ident {
        let pos = self.pos();
        if self.tok() == Tok::Name {
            let name = String::from_utf8_lossy(self.s.lit()).into_owned();
            self.next();
            return Ident { pos, name };
        }
        self.syntax_error("expected name");
        self.advance(&[]);
        Ident { pos, name: "_".into() }
    }
    fn name_list(&mut self, first: Option<Ident>) -> Vec<Ident> {
        let mut v = vec![first.unwrap_or_else(|| self.name())];
        while self.got(Tok::Comma) {
            v.push(self.name());
        }
        v
    }

    /// `name` was parsed already.
    fn qualified_name(&mut self, name: Option<Ident>) -> Expr {
        let n = match name {
            Some(n) => n,
            None if self.tok() == Tok::Name => self.name(),
            None => {
                let n = Ident { pos: self.pos(), name: "_".into() };
                self.syntax_error("expected name");
                self.advance(&[Tok::Dot, Tok::Semi, Tok::RBrace]);
                n
            }
        };
        let mut x = self.name_expr(n);
        if self.got(Tok::Dot) {
            let sel = self.name();
            x = self.mk(x.pos, ExprKind::Selector(Box::new(x), sel));
        }
        if self.got(Tok::LBrack) {
            let args = if self.tok() == Tok::RBrack {
                self.syntax_error("expected type argument list");
                vec![self.bad()]
            } else {
                self.type_list(true).0
            };
            self.want(Tok::RBrack);
            x = self.mk(x.pos, ExprKind::Index(Box::new(x), args));
        }
        x
    }

    fn expr_list(&mut self) -> Vec<Expr> {
        let mut v = vec![self.expr()];
        while self.got(Tok::Comma) {
            v.push(self.expr());
        }
        v
    }

    /// A non-empty list of types and whether it contains a comma, maybe at the end.
    /// Unless `strict`, the first element may be an ordinary expression.
    fn type_list(&mut self, strict: bool) -> (Vec<Expr>, bool) {
        self.xnest += 1;
        let mut v = vec![if strict { self.ty() } else { self.expr() }];
        let mut comma = false;
        while self.got(Tok::Comma) {
            comma = true;
            match self.type_or_nil() {
                Some(t) => v.push(t),
                None => break,
            }
        }
        self.xnest -= 1;
        (v, comma)
    }
}

fn to_params(list: Vec<Par>) -> (Vec<Param>, bool) {
    let variadic = list.last().is_some_and(|p| p.dots.is_some());
    (list.into_iter().filter_map(|p| Some(Param { name: p.name, ty: p.ty? })).collect(), variadic)
}
fn to_tparams(list: Vec<Par>) -> Vec<TypeParam> {
    list.into_iter().filter_map(|p| Some(TypeParam { name: p.name?, constraint: p.ty? })).collect()
}

/// Can `x` only be a type element? False if it could also be a value.
fn is_type_elem(x: &Expr) -> bool {
    match &x.kind {
        ExprKind::ArrayType(..) | ExprKind::StructType(_) | ExprKind::FuncType(_) | ExprKind::InterfaceType(_)
        | ExprKind::SliceType(_) | ExprKind::MapType(..) | ExprKind::ChanType(..) | ExprKind::Unary(UnOp::Tilde, _) => true,
        ExprKind::Star(x) | ExprKind::Unary(_, x) | ExprKind::Paren(x) => is_type_elem(x),
        ExprKind::Binary(_, x, y) => is_type_elem(x) || is_type_elem(y),
        _ => false,
    }
}

/// Must `x` syntactically be a value?
fn is_value(x: &Expr) -> bool {
    match &x.kind {
        ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Imag(_) | ExprKind::Char(_) | ExprKind::Str(_)
        | ExprKind::CompositeLit { .. } | ExprKind::FuncLit { .. } | ExprKind::Slice(..) | ExprKind::TypeAssert(..)
        | ExprKind::Call { .. } | ExprKind::Unary(..) | ExprKind::Binary(..) => true,
        ExprKind::Paren(x) => is_value(x),
        ExprKind::Index(x, args) => is_value(x) || matches!(&args[..], [a] if is_value(a)),
        _ => false,
    }
}

/// Splits the start of a type parameter list that was parsed as an expression into
/// a name and a type, e.g. `P *E` into P and *E. Unless `force`, only if the type can
/// be nothing else. A mere name has no type. `Err` returns the expression.
fn extract_name(x: Expr, force: bool) -> Result<(Ident, Option<Expr>), Expr> {
    if !splits(&x, force) && !matches!(x.kind, ExprKind::Ident(_)) {
        return Err(x);
    }
    let Expr { id, pos, op, end, kind } = x;
    Ok(match kind {
        ExprKind::Ident(name) => (Ident { pos, name }, None),
        ExprKind::Binary(BinOp::Or, l, r) => {
            let force = force || is_type_elem(&r);
            let (n, lhs) = extract_name(*l, force)?;
            let lhs = lhs.expect("checked by splits");
            (n, Some(Expr { id, pos, op, end, kind: ExprKind::Binary(BinOp::Or, Box::new(lhs), r) }))
        }
        ExprKind::Binary(_, n, t) => (extract_name(*n, false)?.0, Some(Expr { id, pos, op, end, kind: ExprKind::Star(t) })),
        ExprKind::Call { fun, mut args, .. } => (extract_name(*fun, false)?.0, args.pop().map(into_unparen)),
        _ => unreachable!("checked by splits"),
    })
}
fn splits(x: &Expr, force: bool) -> bool {
    let is_name = |x: &Expr| matches!(x.kind, ExprKind::Ident(_));
    match &x.kind {
        ExprKind::Binary(BinOp::Mul, n, t) => is_name(n) && (force || is_type_elem(t)),
        ExprKind::Binary(BinOp::Or, l, r) => splits(l, force || is_type_elem(r)),
        ExprKind::Call { fun, args, spread: false } => is_name(fun) && matches!(&args[..], [a] if force || is_type_elem(a)),
        _ => false,
    }
}

/// The name of an embedded field of the given type.
fn embedded_name(t: &Expr) -> Option<Ident> {
    match &t.kind {
        ExprKind::Ident(n) => Some(Ident { pos: t.pos, name: n.clone() }),
        ExprKind::Selector(_, s) => Some(s.clone()),
        ExprKind::Star(x) if !matches!(x.kind, ExprKind::Star(_)) => embedded_name(x),
        ExprKind::Index(x, _) => embedded_name(x),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SourceMap;

    fn errors(src: &str) -> Vec<String> {
        let mut m = SourceMap::default();
        let base = m.add("dir/x.go", src.as_bytes());
        parse(src.as_bytes(), base, &mut 0).1.into_iter().map(|e| format!("{}: {}", m.position(e.pos), e.msg)).collect()
    }

    #[test]
    fn reports_all_errors() {
        let src = "package p\nfunc f() {\n\tif x = 1 {\n\t}\n\tfor i := 0; i < 1 {\n\t}\n}\nvar x = 0x\nfunc g(a int, string)\n";
        let want = [
            "dir/x.go:3:7: syntax error: cannot use assignment x = 1 as value",
            "dir/x.go:5:20: syntax error: unexpected {, expected semicolon or newline",
            "dir/x.go:6:2: syntax error: unexpected }, expected expression",
            "dir/x.go:6:2: syntax error: unexpected }, expected { after for clause",
            "dir/x.go:8:11: hexadecimal literal has no digits",
            "dir/x.go:9:21: syntax error: missing parameter type",
        ];
        assert_eq!(errors(src), want);
    }

    #[test]
    fn line_directives() {
        let src = "package p\n//line a.go:10\nvar 1\n//line /b.go:5:3\nvar 2\n/*line :7:1*/var 3\n//line c.go:0\n";
        let want = [
            "dir/a.go:10: syntax error: unexpected literal 1, expected name",
            "/b.go:5:7: syntax error: unexpected literal 2, expected name",
            "/b.go:7:5: syntax error: unexpected literal 3, expected name",
            "/b.go:8:13: invalid line number: 0",
        ];
        let got: Vec<_> = errors(src).into_iter().filter(|e| !e.ends_with("type")).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn versions_and_pragmas() {
        let src = b"//go:build linux && go1.21\n\npackage p\n\n//go:noinline\nfunc f() {}\n\n//go:nosplit\nimport \"x\"\nvar x = 1 //go:foo\n";
        let (f, errs) = parse(src, 1, &mut 0);
        assert_eq!((f.go_version.as_str(), errs.len()), ("go1.21", 1));
        let owners: Vec<_> = f.pragmas.iter().map(|p| (&p.text[..], p.owner.is_some(), p.blank)).collect();
        assert_eq!(owners, [("go:build linux && go1.21", true, true), ("go:noinline", true, true), ("go:nosplit", true, true), ("go:foo", false, false)]);
    }

    /// Deeply nested input must not exhaust the stack of the main thread.
    #[test]
    fn nesting() {
        let check = || {
            for (open, mid) in [("(", "x"), ("[]int{", "1"), ("func() { x := ", "1"), ("- ", "1"), ("[]", "int"), ("struct { a ", "int")] {
                let e = errors(&format!("package p\nvar _ = {}{mid}", open.repeat(20000)));
                assert!(e[0].ends_with("exceeded maximum nesting depth"), "{open}: {e:?}");
            }
            for s in ["{", "if x {} else ", "if x {", "L: ", "switch { case x: "] {
                let e = errors(&format!("package p\nfunc f() {{ {}", s.repeat(20000)));
                assert!(e[0].ends_with("exceeded maximum nesting depth"), "{s}: {e:?}");
            }
        };
        std::thread::Builder::new().stack_size(8 << 20).spawn(check).unwrap().join().unwrap();
    }
}
