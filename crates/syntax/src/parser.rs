//! Recursive-descent parser. Stops at the first error (M2 adds recovery).

use crate::ast::*;
use crate::scanner::{scan, Kw, Tok};
use crate::{Error, Pos};

type R<T> = Result<T, Error>;

struct Parser<'a> {
    toks: Vec<(Pos, Tok)>,
    i: usize,
    next_id: &'a mut ExprId,
    /// Negative inside control clause headers, where `T {` opens the block.
    expr_lev: i32,
    depth: u32,
}

/// Parses one file. `next_id` supplies expression ids and is advanced.
pub fn parse_file(src: &[u8], base: Pos, next_id: &mut ExprId) -> R<File> {
    let scanned = scan(src, base)?;
    let mut p = Parser { toks: scanned.toks, i: 0, next_id, expr_lev: 0, depth: 0 };
    let mut f = p.file()?;
    f.pos = base;
    f.directives = scanned.directives;
    Ok(f)
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Eof => "EOF".into(),
        Tok::Ident(s) => format!("name {s}"),
        Tok::Int(s) | Tok::Float(s) => format!("literal {s}"),
        Tok::Imag(s) => format!("literal {s}i"),
        Tok::Char(c) => format!("literal {:?}", char::from_u32(*c).unwrap_or('?')),
        Tok::Str(s) => format!("literal {:?}", String::from_utf8_lossy(s)),
        Tok::Op(o) => o.text().into(),
        Tok::OpAssign(o) => format!("{}=", o.text()),
        Tok::Star => "*".into(),
        Tok::Not => "!".into(),
        Tok::Tilde => "~".into(),
        Tok::Arrow => "<-".into(),
        Tok::Assign => "=".into(),
        Tok::Define => ":=".into(),
        Tok::Inc => "++".into(),
        Tok::Dec => "--".into(),
        Tok::LParen => "(".into(),
        Tok::RParen => ")".into(),
        Tok::LBrack => "[".into(),
        Tok::RBrack => "]".into(),
        Tok::LBrace => "{".into(),
        Tok::RBrace => "}".into(),
        Tok::Comma => "comma".into(),
        Tok::Colon => ":".into(),
        Tok::Dot => ".".into(),
        Tok::DotDotDot => "...".into(),
        Tok::Semi(s) => (*s).into(),
        Tok::Kw(k) => format!("keyword {}", k.text()),
    }
}

fn precedence(t: &Tok) -> Option<(BinOp, u8)> {
    use BinOp::*;
    Some(match t {
        Tok::Star => (Mul, 5),
        Tok::Op(o) => (*o, match o {
            LOr => 1,
            LAnd => 2,
            Eq | Ne | Lt | Le | Gt | Ge => 3,
            Add | Sub | Or | Xor => 4,
            Mul | Div | Rem | And | AndNot | Shl | Shr => 5,
        }),
        _ => return None,
    })
}

pub fn unparen(mut e: &Expr) -> &Expr {
    while let ExprKind::Paren(x) = &e.kind {
        e = x;
    }
    e
}

impl Parser<'_> {
    fn tok(&self) -> &Tok {
        &self.toks[self.i].1
    }
    fn peek(&self, n: usize) -> &Tok {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].1
    }
    fn pos(&self) -> Pos {
        self.toks[self.i].0
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.i].1.clone();
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
        t
    }
    fn got(&mut self, t: &Tok) -> bool {
        let g = self.tok() == t;
        if g {
            self.next();
        }
        g
    }
    fn got_kw(&mut self, k: Kw) -> bool {
        self.got(&Tok::Kw(k))
    }
    fn unexpected<T>(&self, context: &str) -> R<T> {
        Err(Error { pos: self.pos(), msg: format!("syntax error: unexpected {}{context}", describe(self.tok())) })
    }
    fn error<T>(&self, pos: Pos, msg: impl Into<String>) -> R<T> {
        Err(Error { pos, msg: format!("syntax error: {}", msg.into()) })
    }
    fn want(&mut self, t: Tok) -> R<Pos> {
        let pos = self.pos();
        if self.got(&t) {
            Ok(pos)
        } else {
            self.unexpected(&format!(", expected {}", describe(&t)))
        }
    }
    fn mk(&mut self, pos: Pos, kind: ExprKind) -> Expr {
        let id = *self.next_id;
        *self.next_id += 1;
        let end = self.toks[self.i.saturating_sub(1)].0.max(pos);
        Expr { id, pos, end, kind }
    }
    fn ident(&mut self) -> R<Ident> {
        let pos = self.pos();
        if let Tok::Ident(name) = self.tok() {
            let name = name.clone();
            self.next();
            Ok(Ident { pos, name })
        } else {
            self.unexpected(", expected name")
        }
    }
    /// A statement or declaration ends at `;` or before a closing `)` or `}`.
    fn end_of(&mut self, context: &str) -> R<()> {
        match self.tok() {
            Tok::Semi(_) => {
                self.next();
                Ok(())
            }
            Tok::RParen | Tok::RBrace => Ok(()),
            _ => self.unexpected(context),
        }
    }
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let old = std::mem::replace(&mut self.expr_lev, 0);
        let r = f(self);
        self.expr_lev = old;
        r
    }

    // ---- declarations

    fn file(&mut self) -> R<File> {
        if !self.got_kw(Kw::Package) {
            return self.error(self.pos(), "package statement must be first");
        }
        let package = self.ident()?;
        self.end_of(" after package clause")?;
        let mut imports = vec![];
        while self.got_kw(Kw::Import) {
            self.group(|p, _| {
                let pos = p.pos();
                let name = match p.tok() {
                    Tok::Dot => {
                        p.next();
                        Some(Ident { pos, name: ".".into() })
                    }
                    Tok::Ident(_) => Some(p.ident()?),
                    _ => None,
                };
                match p.next() {
                    Tok::Str(s) => {
                        let path = String::from_utf8_lossy(&s).into_owned();
                        imports.push(Import { pos, name, path });
                        Ok(())
                    }
                    _ => p.error(pos, "missing import path; require quoted string"),
                }
            })?;
            self.end_of(" after top level declaration")?;
        }
        let mut decls = vec![];
        while *self.tok() != Tok::Eof {
            match self.tok() {
                Tok::Semi(_) => {
                    self.next();
                    continue;
                }
                Tok::Kw(Kw::Func) => {
                    let d = self.func_decl()?;
                    decls.push(Decl::Func(Box::new(d)));
                }
                Tok::Kw(Kw::Const | Kw::Var | Kw::Type) => self.gen_decl(&mut decls)?,
                Tok::Kw(Kw::Import) => return self.error(self.pos(), "imports must appear before other declarations"),
                _ => return self.error(self.pos(), "non-declaration statement outside function body"),
            }
            if *self.tok() != Tok::Eof {
                match self.tok() {
                    Tok::Semi(_) => {
                        self.next();
                    }
                    _ => return self.unexpected(" after top level declaration"),
                }
            }
        }
        Ok(File { pos: 0, package, imports, decls, directives: vec![] })
    }

    fn group(&mut self, mut f: impl FnMut(&mut Self, u32) -> R<()>) -> R<()> {
        if !self.got(&Tok::LParen) {
            return f(self, 0);
        }
        let mut n = 0;
        while *self.tok() != Tok::RParen {
            f(self, n)?;
            n += 1;
            self.end_of(", expected semicolon, newline, or )")?;
        }
        self.want(Tok::RParen)?;
        Ok(())
    }

    fn gen_decl(&mut self, out: &mut Vec<Decl>) -> R<()> {
        let kw = self.next();
        match kw {
            Tok::Kw(Kw::Type) => self.group(|p, _| {
                let d = p.type_spec()?;
                out.push(Decl::Type(d));
                Ok(())
            }),
            Tok::Kw(Kw::Var) => self.group(|p, _| {
                let s = p.value_spec(0)?;
                if s.ty.is_none() && s.values.is_empty() {
                    return p.unexpected(", expected type");
                }
                out.push(Decl::Var(s));
                Ok(())
            }),
            _ => {
                let mut prev: Option<(Option<Expr>, Vec<Expr>)> = None;
                self.group(|p, iota| {
                    let mut s = p.value_spec(iota)?;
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
                    Ok(())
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

    fn value_spec(&mut self, iota: u32) -> R<ValueSpec> {
        let pos = self.pos();
        let mut names = vec![self.ident()?];
        while self.got(&Tok::Comma) {
            names.push(self.ident()?);
        }
        let ty = match self.tok() {
            Tok::Assign | Tok::Semi(_) | Tok::RParen | Tok::RBrace => None,
            _ => Some(self.ty()?),
        };
        let values = if self.got(&Tok::Assign) { self.expr_list()? } else { vec![] };
        Ok(ValueSpec { pos, names, ty, values, iota, inherited: false })
    }

    fn type_spec(&mut self) -> R<TypeSpec> {
        let name = self.ident()?;
        let mut tparams = vec![];
        if *self.tok() == Tok::LBrack && self.looks_like_tparams() {
            tparams = self.type_params()?;
        }
        let alias = self.got(&Tok::Assign);
        let ty = self.ty()?;
        Ok(TypeSpec { name, tparams, alias, ty })
    }

    /// At `[` in a type declaration: are these type parameters or an array length?
    fn looks_like_tparams(&self) -> bool {
        if !matches!(self.peek(1), Tok::Ident(_)) {
            return false;
        }
        match self.peek(2) {
            Tok::Ident(_) | Tok::Comma | Tok::Tilde | Tok::LBrack | Tok::Arrow => true,
            Tok::Kw(_) => true,
            // `[P *T]` is an array length; `[P *T,]` and `[P *T|...]` are not.
            Tok::Star | Tok::LParen => {
                let mut depth = 0;
                for (_, t) in &self.toks[self.i + 2..] {
                    match t {
                        Tok::LParen | Tok::LBrack | Tok::LBrace => depth += 1,
                        Tok::RBrack if depth == 0 => return false,
                        Tok::RParen | Tok::RBrack | Tok::RBrace => depth -= 1,
                        Tok::Comma | Tok::Op(BinOp::Or) | Tok::Tilde if depth == 0 => return true,
                        Tok::Kw(Kw::Interface) | Tok::Eof | Tok::Semi(_) => return matches!(t, Tok::Kw(_)),
                        _ => {}
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn type_params(&mut self) -> R<Vec<TypeParam>> {
        self.want(Tok::LBrack)?;
        if *self.tok() == Tok::RBrack {
            return self.error(self.pos(), "empty type parameter list");
        }
        let mut out = vec![];
        while *self.tok() != Tok::RBrack {
            let mut names = vec![self.ident()?];
            while self.got(&Tok::Comma) {
                names.push(self.ident()?);
            }
            let constraint = self.nested(|p| p.constraint())?;
            out.extend(names.into_iter().map(|name| TypeParam { name, constraint: constraint.clone() }));
            if !self.got(&Tok::Comma) {
                break;
            }
        }
        self.want(Tok::RBrack)?;
        Ok(out)
    }

    /// A union of possibly `~`-prefixed types.
    fn constraint(&mut self) -> R<Expr> {
        let mut x = self.constraint_term()?;
        while *self.tok() == Tok::Op(BinOp::Or) {
            let pos = self.pos();
            self.next();
            let y = self.constraint_term()?;
            x = self.mk(pos, ExprKind::Binary(BinOp::Or, Box::new(x), Box::new(y)));
        }
        Ok(x)
    }
    fn constraint_term(&mut self) -> R<Expr> {
        let pos = self.pos();
        if self.got(&Tok::Tilde) {
            let t = self.ty()?;
            return Ok(self.mk(pos, ExprKind::Unary(UnOp::Tilde, Box::new(t))));
        }
        self.ty()
    }

    fn func_decl(&mut self) -> R<FuncDecl> {
        let pos = self.pos();
        self.next();
        let mut recv = None;
        if *self.tok() == Tok::LParen {
            let rpos = self.pos();
            let (mut list, variadic) = self.params()?;
            match list.len() {
                0 => return self.error(rpos, "method has no receiver"),
                1 if !variadic => recv = list.pop(),
                1 => return self.error(rpos, "invalid use of ..."),
                _ => return self.error(rpos, "method has multiple receivers"),
            }
        }
        let name = self.ident()?;
        let tparams = if *self.tok() == Tok::LBrack { self.type_params()? } else { vec![] };
        let sig = self.signature(pos)?;
        let body = if *self.tok() == Tok::LBrace { Some(self.nested(|p| p.block())?) } else { None };
        Ok(FuncDecl { pos, recv, name, tparams, sig, body })
    }

    fn signature(&mut self, pos: Pos) -> R<FuncType> {
        if *self.tok() != Tok::LParen {
            return self.unexpected(", expected (");
        }
        let (params, variadic) = self.params()?;
        let results = if *self.tok() == Tok::LParen {
            let rpos = self.pos();
            let (r, v) = self.params()?;
            if v {
                return self.error(rpos, "can only use ... with final parameter in list");
            }
            r
        } else if let Some(ty) = self.try_type()? {
            vec![Param { name: None, ty }]
        } else {
            vec![]
        };
        Ok(FuncType { pos, params, results, variadic })
    }

    /// Parses `(a, b T, c ...U)` or `(T, U)`.
    fn params(&mut self) -> R<(Vec<Param>, bool)> {
        self.want(Tok::LParen)?;
        self.nested(|p| {
            // Each entry is (name, type, has dots); an entry with one part is
            // either a type or a name whose type follows later.
            let mut entries: Vec<(Option<Ident>, Option<Expr>, bool)> = vec![];
            let mut named = false;
            while *p.tok() != Tok::RParen {
                if p.got(&Tok::DotDotDot) {
                    let t = p.ty()?;
                    entries.push((None, Some(t), true));
                } else {
                    let starts_named = matches!(p.tok(), Tok::Ident(_))
                        && !matches!(p.peek(1), Tok::Comma | Tok::RParen | Tok::Dot)
                        && !(*p.peek(1) == Tok::LBrack && p.bracket_is_instantiation());
                    if starts_named {
                        let name = p.ident()?;
                        let dots = p.got(&Tok::DotDotDot);
                        let t = p.ty()?;
                        named = true;
                        entries.push((Some(name), Some(t), dots));
                    } else {
                        let t = p.ty()?;
                        entries.push((None, Some(t), false));
                    }
                }
                if !p.got(&Tok::Comma) {
                    if *p.tok() != Tok::RParen {
                        return p.unexpected(", expected )");
                    }
                    break;
                }
            }
            let end = p.want(Tok::RParen)?;
            let last = entries.len().saturating_sub(1);
            if let Some((i, _)) = entries.iter().enumerate().find(|(i, e)| e.2 && *i != last) {
                let pos = entries[i].1.as_ref().unwrap().pos;
                return p.error(pos, "can only use ... with final parameter in list");
            }
            let variadic = entries.last().is_some_and(|e| e.2);
            let mut out = vec![];
            if !named {
                out.extend(entries.into_iter().map(|(_, t, _)| Param { name: None, ty: t.unwrap() }));
            } else {
                let mut ty: Option<Expr> = None;
                for (name, t, _) in entries.into_iter().rev() {
                    if let Some(name) = name {
                        ty = t;
                        out.push(Param { name: Some(name), ty: ty.clone().unwrap() });
                    } else {
                        let t = t.unwrap();
                        match (t.kind, &ty) {
                            (ExprKind::Ident(name), Some(ty)) => {
                                out.push(Param { name: Some(Ident { pos: t.pos, name }), ty: ty.clone() })
                            }
                            (ExprKind::Ident(_), None) => return p.error(end, "mixed named and unnamed parameters"),
                            _ => return p.error(t.pos, "mixed named and unnamed parameters"),
                        }
                    }
                }
                out.reverse();
            }
            Ok((out, variadic))
        })
    }

    /// At `name [` in a parameter list: `name[T]` (a type) or `name []T`?
    fn bracket_is_instantiation(&self) -> bool {
        if *self.peek(2) == Tok::RBrack {
            return false;
        }
        // Find the matching bracket; an array type is followed by its element.
        let mut depth = 0;
        for (k, (_, t)) in self.toks[self.i + 1..].iter().enumerate() {
            match t {
                Tok::LBrack | Tok::LParen | Tok::LBrace => depth += 1,
                Tok::RBrack | Tok::RParen | Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        return matches!(self.peek(k + 2), Tok::Comma | Tok::RParen);
                    }
                }
                Tok::Eof => break,
                _ => {}
            }
        }
        false
    }

    // ---- types

    fn ty(&mut self) -> R<Expr> {
        match self.try_type()? {
            Some(t) => Ok(t),
            None => self.unexpected(", expected type"),
        }
    }

    fn try_type(&mut self) -> R<Option<Expr>> {
        let pos = self.pos();
        Ok(Some(match self.tok() {
            Tok::Ident(_) => self.type_name()?,
            Tok::Star => {
                self.next();
                let t = self.ty()?;
                self.mk(pos, ExprKind::Star(Box::new(t)))
            }
            Tok::LParen => {
                self.next();
                let t = self.nested(|p| p.ty())?;
                self.want(Tok::RParen)?;
                self.mk(pos, ExprKind::Paren(Box::new(t)))
            }
            Tok::LBrack => {
                self.next();
                if self.got(&Tok::RBrack) {
                    let t = self.ty()?;
                    return Ok(Some(self.mk(pos, ExprKind::SliceType(Box::new(t)))));
                }
                let len = if self.got(&Tok::DotDotDot) {
                    ArrayLen::Auto
                } else {
                    ArrayLen::Expr(Box::new(self.nested(|p| p.expr())?))
                };
                self.want(Tok::RBrack)?;
                let t = self.ty()?;
                self.mk(pos, ExprKind::ArrayType(len, Box::new(t)))
            }
            Tok::Arrow => {
                self.next();
                if !self.got_kw(Kw::Chan) {
                    return self.unexpected(", expected chan");
                }
                let t = self.ty()?;
                self.mk(pos, ExprKind::ChanType(ChanDir::Recv, Box::new(t)))
            }
            Tok::Kw(Kw::Chan) => {
                self.next();
                let dir = if self.got(&Tok::Arrow) { ChanDir::Send } else { ChanDir::Both };
                let t = self.ty()?;
                self.mk(pos, ExprKind::ChanType(dir, Box::new(t)))
            }
            Tok::Kw(Kw::Map) => {
                self.next();
                self.want(Tok::LBrack)?;
                let k = self.nested(|p| p.ty())?;
                self.want(Tok::RBrack)?;
                let v = self.ty()?;
                self.mk(pos, ExprKind::MapType(Box::new(k), Box::new(v)))
            }
            Tok::Kw(Kw::Func) => {
                self.next();
                let sig = self.signature(pos)?;
                self.mk(pos, ExprKind::FuncType(sig))
            }
            Tok::Kw(Kw::Struct) => self.struct_type()?,
            Tok::Kw(Kw::Interface) => self.interface_type()?,
            _ => return Ok(None),
        }))
    }

    fn type_name(&mut self) -> R<Expr> {
        let id = self.ident()?;
        let mut x = self.mk(id.pos, ExprKind::Ident(id.name));
        if self.got(&Tok::Dot) {
            let sel = self.ident()?;
            x = self.mk(x.pos, ExprKind::Selector(Box::new(x), sel));
        }
        if *self.tok() == Tok::LBrack {
            self.next();
            let args = self.nested(|p| p.type_list())?;
            self.want(Tok::RBrack)?;
            x = self.mk(x.pos, ExprKind::Index(Box::new(x), args));
        }
        Ok(x)
    }

    fn type_list(&mut self) -> R<Vec<Expr>> {
        let mut v = vec![self.ty()?];
        while self.got(&Tok::Comma) && *self.tok() != Tok::RBrack {
            v.push(self.ty()?);
        }
        Ok(v)
    }

    fn struct_type(&mut self) -> R<Expr> {
        let pos = self.pos();
        self.next();
        self.want(Tok::LBrace)?;
        let fields = self.nested(|p| {
            let mut fields = vec![];
            while *p.tok() != Tok::RBrace {
                let start = fields.len();
                let embedded = match p.tok() {
                    Tok::Star | Tok::LParen => true,
                    Tok::Ident(_) => match p.peek(1) {
                        Tok::Semi(_) | Tok::RBrace | Tok::Dot | Tok::Str(_) => true,
                        // `T[int]` embedded or `a [n]T`.
                        Tok::LBrack => p.embedded_instance(),
                        _ => false,
                    },
                    _ => return p.unexpected(", expected field name or embedded type"),
                };
                if embedded {
                    if *p.tok() == Tok::LParen {
                        return p.error(p.pos(), "cannot parenthesize embedded type");
                    }
                    let ty = p.ty()?;
                    let name = embedded_name(&ty).ok_or_else(|| Error { pos: ty.pos, msg: "syntax error: invalid embedded field type".into() })?;
                    fields.push(Field { name, ty, embedded: true, tag: None });
                } else {
                    let mut names = vec![p.ident()?];
                    while p.got(&Tok::Comma) {
                        names.push(p.ident()?);
                    }
                    let ty = p.ty()?;
                    fields.extend(names.into_iter().map(|name| Field { name, ty: ty.clone(), embedded: false, tag: None }));
                }
                if let Tok::Str(s) = p.tok() {
                    let tag = s.clone();
                    p.next();
                    fields[start..].iter_mut().for_each(|f| f.tag = Some(tag.clone()));
                }
                p.end_of(", expected semicolon, newline, or } after struct field")?;
            }
            Ok(fields)
        })?;
        self.want(Tok::RBrace)?;
        Ok(self.mk(pos, ExprKind::StructType(fields)))
    }

    /// At `name [` in a struct: an embedded instance ends right after `]`.
    fn embedded_instance(&self) -> bool {
        let mut depth = 0;
        for (k, (_, t)) in self.toks[self.i + 1..].iter().enumerate() {
            match t {
                Tok::LBrack => depth += 1,
                Tok::RBrack => {
                    depth -= 1;
                    if depth == 0 {
                        return k > 1 && matches!(self.peek(k + 2), Tok::Semi(_) | Tok::RBrace | Tok::Str(_));
                    }
                }
                Tok::Eof => break,
                _ => {}
            }
        }
        false
    }

    fn interface_type(&mut self) -> R<Expr> {
        let pos = self.pos();
        self.next();
        self.want(Tok::LBrace)?;
        let elems = self.nested(|p| {
            let mut elems = vec![];
            while *p.tok() != Tok::RBrace {
                if matches!(p.tok(), Tok::Ident(_)) && *p.peek(1) == Tok::LParen {
                    let name = p.ident()?;
                    let sig = p.signature(name.pos)?;
                    elems.push(InterfaceElem::Method(name, sig));
                } else {
                    elems.push(InterfaceElem::Embedded(p.constraint()?));
                }
                p.end_of(", expected semicolon, newline, or } after interface element")?;
            }
            Ok(elems)
        })?;
        self.want(Tok::RBrace)?;
        Ok(self.mk(pos, ExprKind::InterfaceType(elems)))
    }

    // ---- expressions

    fn expr_list(&mut self) -> R<Vec<Expr>> {
        let mut v = vec![self.expr()?];
        while self.got(&Tok::Comma) {
            v.push(self.expr()?);
        }
        Ok(v)
    }

    fn expr(&mut self) -> R<Expr> {
        self.depth += 1;
        if self.depth > 5000 {
            return self.error(self.pos(), "exceeded maximum nesting depth");
        }
        let r = self.binary(1);
        self.depth -= 1;
        r
    }

    fn binary(&mut self, min: u8) -> R<Expr> {
        let mut x = self.unary()?;
        while let Some((op, prec)) = precedence(self.tok()) {
            if prec < min {
                break;
            }
            let pos = self.pos();
            self.next();
            let y = self.binary(prec + 1)?;
            x = self.mk(pos, ExprKind::Binary(op, Box::new(x), Box::new(y)));
        }
        Ok(x)
    }

    fn unary(&mut self) -> R<Expr> {
        let pos = self.pos();
        let op = match self.tok() {
            Tok::Op(BinOp::Sub) => UnOp::Neg,
            Tok::Op(BinOp::Add) => UnOp::Plus,
            Tok::Op(BinOp::Xor) => UnOp::Compl,
            Tok::Op(BinOp::And) => UnOp::Addr,
            Tok::Not => UnOp::Not,
            Tok::Tilde => UnOp::Tilde,
            Tok::Arrow if *self.peek(1) == Tok::Kw(Kw::Chan) => {
                let t = self.ty()?;
                return self.primary_suffix(t);
            }
            Tok::Arrow => UnOp::Recv,
            Tok::Star => {
                self.next();
                let x = self.unary()?;
                return Ok(self.mk(pos, ExprKind::Star(Box::new(x))));
            }
            _ => return self.primary(),
        };
        self.next();
        let x = self.unary()?;
        Ok(self.mk(pos, ExprKind::Unary(op, Box::new(x))))
    }

    fn primary(&mut self) -> R<Expr> {
        let pos = self.pos();
        let x = match self.tok().clone() {
            Tok::Ident(s) => {
                self.next();
                self.mk(pos, ExprKind::Ident(s))
            }
            Tok::Int(s) => {
                self.next();
                self.mk(pos, ExprKind::Int(s))
            }
            Tok::Float(s) => {
                self.next();
                self.mk(pos, ExprKind::Float(s))
            }
            Tok::Imag(s) => {
                self.next();
                self.mk(pos, ExprKind::Imag(s))
            }
            Tok::Char(c) => {
                self.next();
                self.mk(pos, ExprKind::Char(c))
            }
            Tok::Str(s) => {
                self.next();
                self.mk(pos, ExprKind::Str(s))
            }
            Tok::LParen => {
                self.next();
                let x = self.nested(|p| p.expr())?;
                self.want(Tok::RParen)?;
                self.mk(pos, ExprKind::Paren(Box::new(x)))
            }
            Tok::Kw(Kw::Func) => {
                self.next();
                let sig = self.signature(pos)?;
                if *self.tok() == Tok::LBrace {
                    let body = self.nested(|p| p.block())?;
                    self.mk(pos, ExprKind::FuncLit { sig, body })
                } else {
                    self.mk(pos, ExprKind::FuncType(sig))
                }
            }
            Tok::LBrack | Tok::Kw(Kw::Chan | Kw::Map | Kw::Struct | Kw::Interface) => self.ty()?,
            _ => return self.unexpected(", expected expression"),
        };
        self.primary_suffix(x)
    }

    fn primary_suffix(&mut self, mut x: Expr) -> R<Expr> {
        loop {
            let _pos = self.pos();
            match self.tok() {
                Tok::Dot => {
                    self.next();
                    if self.got(&Tok::LParen) {
                        let t = if self.got_kw(Kw::Type) { None } else { Some(Box::new(self.nested(|p| p.ty())?)) };
                        self.want(Tok::RParen)?;
                        x = self.mk(x.pos, ExprKind::TypeAssert(Box::new(x), t));
                    } else {
                        let sel = self.ident()?;
                        x = self.mk(x.pos, ExprKind::Selector(Box::new(x), sel));
                    }
                }
                Tok::LBrack => {
                    self.next();
                    x = self.nested(|p| p.index_or_slice(x.pos, x))?;
                }
                Tok::LParen => {
                    self.next();
                    let (args, spread) = self.nested(|p| {
                        let (mut args, mut spread) = (vec![], false);
                        while *p.tok() != Tok::RParen {
                            args.push(p.expr()?);
                            spread = p.got(&Tok::DotDotDot);
                            if !p.got(&Tok::Comma) || spread {
                                break;
                            }
                        }
                        Ok((args, spread))
                    })?;
                    if *self.tok() != Tok::RParen {
                        return self.unexpected(" in argument list; possibly missing comma or )");
                    }
                    self.next();
                    x = self.mk(x.pos, ExprKind::Call { fun: Box::new(x), args, spread });
                }
                Tok::LBrace => {
                    let named = match &x.kind {
                        ExprKind::Ident(_) => true,
                        ExprKind::Selector(b, _) => matches!(b.kind, ExprKind::Ident(_)),
                        ExprKind::Index(b, _) => match &b.kind {
                            ExprKind::Ident(_) => true,
                            ExprKind::Selector(b, _) => matches!(b.kind, ExprKind::Ident(_)),
                            _ => false,
                        },
                        _ => false,
                    };
                    let literal = matches!(
                        x.kind,
                        ExprKind::ArrayType(..) | ExprKind::SliceType(_) | ExprKind::StructType(_) | ExprKind::MapType(..)
                    );
                    if !(literal || (named && self.expr_lev >= 0)) {
                        return Ok(x);
                    }
                    let pos = x.pos;
                    let elems = self.literal_value()?;
                    x = self.mk(pos, ExprKind::CompositeLit { ty: Some(Box::new(x)), elems });
                }
                _ => return Ok(x),
            }
        }
    }

    fn index_or_slice(&mut self, pos: Pos, x: Expr) -> R<Expr> {
        if *self.tok() == Tok::RBrack {
            return self.error(self.pos(), "expected operand");
        }
        let mut parts: [Option<Box<Expr>>; 3] = [None, None, None];
        if *self.tok() != Tok::Colon {
            let first = self.expr()?;
            if *self.tok() != Tok::Colon {
                let mut list = vec![first];
                while self.got(&Tok::Comma) && *self.tok() != Tok::RBrack {
                    list.push(self.ty()?);
                }
                self.want(Tok::RBrack)?;
                return Ok(self.mk(pos, ExprKind::Index(Box::new(x), list)));
            }
            parts[0] = Some(Box::new(first));
        }
        let mut n = 1;
        while n < 3 && self.got(&Tok::Colon) {
            if !matches!(self.tok(), Tok::Colon | Tok::RBrack) {
                parts[n] = Some(Box::new(self.expr()?));
            }
            n += 1;
        }
        if n == 3 {
            if parts[1].is_none() {
                return self.error(self.pos(), "middle index required in 3-index slice");
            }
            if parts[2].is_none() {
                return self.error(self.pos(), "final index required in 3-index slice");
            }
        }
        self.want(Tok::RBrack)?;
        Ok(self.mk(pos, ExprKind::Slice(Box::new(x), parts)))
    }

    fn literal_value(&mut self) -> R<Vec<Element>> {
        self.want(Tok::LBrace)?;
        let elems = self.nested(|p| {
            let mut elems = vec![];
            while *p.tok() != Tok::RBrace {
                let mut value = p.element()?;
                let mut key = None;
                if p.got(&Tok::Colon) {
                    key = Some(value);
                    value = p.element()?;
                }
                elems.push(Element { key, value });
                if !p.got(&Tok::Comma) {
                    break;
                }
            }
            Ok(elems)
        })?;
        if *self.tok() != Tok::RBrace {
            return self.unexpected(" in composite literal; possibly missing comma or }");
        }
        self.next();
        Ok(elems)
    }
    fn element(&mut self) -> R<Expr> {
        if *self.tok() == Tok::LBrace {
            let pos = self.pos();
            let elems = self.literal_value()?;
            return Ok(self.mk(pos, ExprKind::CompositeLit { ty: None, elems }));
        }
        self.expr()
    }

    // ---- statements

    fn block(&mut self) -> R<Block> {
        let pos = self.want(Tok::LBrace)?;
        let stmts = self.stmts()?;
        let end = self.want(Tok::RBrace)?;
        Ok(Block { pos, stmts, end })
    }

    fn stmts(&mut self) -> R<Vec<Stmt>> {
        let mut v = vec![];
        while !matches!(self.tok(), Tok::RBrace | Tok::Eof | Tok::Kw(Kw::Case | Kw::Default)) {
            let s = self.stmt()?;
            if !matches!(s.kind, StmtKind::Empty) {
                v.push(s);
            }
            match self.tok() {
                Tok::Semi(_) => {
                    self.next();
                }
                Tok::RBrace | Tok::Kw(Kw::Case | Kw::Default) => {}
                _ => return self.unexpected(" at end of statement"),
            }
        }
        Ok(v)
    }

    fn stmt(&mut self) -> R<Stmt> {
        let pos = self.pos();
        let kind = match self.tok() {
            Tok::Semi(_) | Tok::RBrace => StmtKind::Empty,
            Tok::LBrace => StmtKind::Block(self.block()?),
            Tok::Ident(_) if *self.peek(1) == Tok::Colon => {
                let label = self.ident()?;
                self.next();
                if *self.tok() == Tok::RBrace {
                    StmtKind::Labeled(label, Box::new(Stmt { pos, kind: StmtKind::Empty }))
                } else {
                    StmtKind::Labeled(label, Box::new(self.stmt()?))
                }
            }
            Tok::Kw(k) => match k {
                Kw::Const | Kw::Var | Kw::Type => {
                    let mut d = vec![];
                    self.gen_decl(&mut d)?;
                    StmtKind::Decl(d)
                }
                Kw::Go | Kw::Defer => {
                    let is_go = *k == Kw::Go;
                    let what = k.text();
                    self.next();
                    let x = self.expr()?;
                    if !matches!(unparen(&x).kind, ExprKind::Call { .. }) {
                        return self.error(x.pos, format!("expression in {what} must be function call"));
                    }
                    if matches!(x.kind, ExprKind::Paren(_)) {
                        return self.error(x.pos, format!("expression in {what} must not be parenthesized"));
                    }
                    if is_go { StmtKind::Go(x) } else { StmtKind::Defer(x) }
                }
                Kw::Return => {
                    self.next();
                    StmtKind::Return(if matches!(self.tok(), Tok::Semi(_) | Tok::RBrace) { vec![] } else { self.expr_list()? })
                }
                Kw::Break | Kw::Continue => {
                    let b = *k == Kw::Break;
                    self.next();
                    let label = if matches!(self.tok(), Tok::Ident(_)) { Some(self.ident()?) } else { None };
                    if b { StmtKind::Break(label) } else { StmtKind::Continue(label) }
                }
                Kw::Goto => {
                    self.next();
                    StmtKind::Goto(self.ident()?)
                }
                Kw::Fallthrough => {
                    self.next();
                    StmtKind::Fallthrough
                }
                Kw::If => self.if_stmt()?,
                Kw::For => self.for_stmt()?,
                Kw::Switch => self.switch_stmt()?,
                Kw::Select => self.select_stmt()?,
                Kw::Func | Kw::Struct | Kw::Map | Kw::Chan | Kw::Interface => self.simple_stmt()?.kind,
                _ => return self.unexpected(", expected }"),
            },
            _ => self.simple_stmt()?.kind,
        };
        Ok(Stmt { pos, kind })
    }

    fn simple_stmt(&mut self) -> R<Stmt> {
        let start = self.pos();
        let lhs = self.expr_list()?;
        let pos = self.pos();
        let single = lhs.len() == 1;
        let kind = match self.tok().clone() {
            Tok::Define => {
                self.next();
                StmtKind::Define { lhs, rhs: self.expr_list()? }
            }
            Tok::Assign => {
                self.next();
                StmtKind::Assign { op: None, lhs, rhs: self.expr_list()? }
            }
            _ if !single => return self.unexpected(", expected := or = or comma"),
            Tok::OpAssign(op) => {
                self.next();
                StmtKind::Assign { op: Some(op), lhs, rhs: vec![self.expr()?] }
            }
            Tok::Inc | Tok::Dec => {
                let inc = self.next() == Tok::Inc;
                StmtKind::IncDec(lhs.into_iter().next().unwrap(), inc)
            }
            Tok::Arrow => {
                self.next();
                let v = self.expr()?;
                StmtKind::Send(lhs.into_iter().next().unwrap(), v)
            }
            _ => {
                return Ok(Stmt { pos: start, kind: StmtKind::Expr(lhs.into_iter().next().unwrap()) });
            }
        };
        Ok(Stmt { pos, kind })
    }

    /// Runs `f` with composite literals of bare type names disabled.
    fn header<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let old = std::mem::replace(&mut self.expr_lev, -1);
        let r = f(self);
        self.expr_lev = old;
        r
    }

    fn if_stmt(&mut self) -> R<StmtKind> {
        self.next();
        if *self.tok() == Tok::LBrace {
            return self.error(self.pos(), "missing condition in if statement");
        }
        let (init, cond) = self.header(|p| {
            let mut init = None;
            if !matches!(p.tok(), Tok::Semi(_)) {
                let s = p.simple_stmt()?;
                if !matches!(p.tok(), Tok::Semi(_)) {
                    return Ok((None, s));
                }
                init = Some(Box::new(s));
            }
            p.next();
            if *p.tok() == Tok::LBrace {
                return p.error(p.pos(), "missing condition in if statement");
            }
            Ok((init, p.simple_stmt()?))
        })?;
        let StmtKind::Expr(cond) = cond.kind else {
            return self.error(cond.pos, "cannot use assignment or other statement as value");
        };
        let then = self.block()?;
        let els = if self.got_kw(Kw::Else) {
            let pos = self.pos();
            let kind = match self.tok() {
                Tok::Kw(Kw::If) => self.if_stmt()?,
                Tok::LBrace => StmtKind::Block(self.block()?),
                _ => return self.error(self.pos(), "else must be followed by if or statement block"),
            };
            Some(Box::new(Stmt { pos, kind }))
        } else {
            None
        };
        Ok(StmtKind::If { init, cond, then, els })
    }

    fn range_clause(&mut self, lhs: Vec<Expr>, define: bool) -> R<StmtKind> {
        self.next(); // range
        let x = self.expr()?;
        if lhs.len() > 2 {
            return self.error(lhs[2].pos, "range clause permits at most two iteration variables");
        }
        let mut it = lhs.into_iter();
        let (key, value) = (it.next(), it.next());
        let empty = Block { pos: x.pos, stmts: vec![], end: x.pos };
        Ok(StmtKind::Range { key, value, define, x, body: empty })
    }

    fn for_stmt(&mut self) -> R<StmtKind> {
        self.next();
        let mut s = self.header(|p| {
            let (mut init, mut cond, mut post) = (None, None, None);
            if *p.tok() == Tok::Kw(Kw::Range) {
                return p.range_clause(vec![], false);
            }
            if *p.tok() != Tok::LBrace {
                if !matches!(p.tok(), Tok::Semi(_)) {
                    // Look for `lhs = range x` before committing to a statement.
                    let start = p.pos();
                    let lhs = p.expr_list()?;
                    if matches!(p.tok(), Tok::Define | Tok::Assign) && *p.peek(1) == Tok::Kw(Kw::Range) {
                        let define = p.next() == Tok::Define;
                        return p.range_clause(lhs, define);
                    }
                    p.i = p.toks.partition_point(|t| t.0 < start);
                    init = Some(Box::new(p.simple_stmt()?));
                }
                if matches!(p.tok(), Tok::Semi(_)) {
                    p.next();
                    if !matches!(p.tok(), Tok::Semi(_)) {
                        if *p.tok() == Tok::LBrace {
                            return p.error(p.pos(), "expected for loop condition");
                        }
                        cond = Some(p.simple_stmt()?);
                    }
                    if !matches!(p.tok(), Tok::Semi(_)) {
                        return p.unexpected(", expected { after for clause");
                    }
                    p.next();
                    if *p.tok() != Tok::LBrace {
                        let s = p.simple_stmt()?;
                        if matches!(s.kind, StmtKind::Define { .. }) {
                            return p.error(s.pos, "cannot declare in post statement of for loop");
                        }
                        post = Some(Box::new(s));
                    }
                } else {
                    cond = init.take().map(|s| *s);
                }
            }
            let cond = match cond {
                None => None,
                Some(Stmt { kind: StmtKind::Expr(e), .. }) => Some(e),
                Some(s) => return p.error(s.pos, "cannot use assignment or other statement as value"),
            };
            let body = Block { pos: 0, stmts: vec![], end: 0 };
            Ok(StmtKind::For { init, cond, post, body })
        })?;
        if *self.tok() != Tok::LBrace {
            return self.unexpected(", expected { after for clause");
        }
        let b = self.block()?;
        match &mut s {
            StmtKind::For { body, .. } | StmtKind::Range { body, .. } => *body = b,
            _ => unreachable!(),
        }
        Ok(s)
    }

    fn switch_stmt(&mut self) -> R<StmtKind> {
        self.next();
        let (init, tag) = self.header(|p| {
            let (mut init, mut tag) = (None, None);
            if *p.tok() != Tok::LBrace {
                if !matches!(p.tok(), Tok::Semi(_)) {
                    tag = Some(p.simple_stmt()?);
                }
                if matches!(p.tok(), Tok::Semi(_)) {
                    p.next();
                    init = tag.take().map(Box::new);
                    if *p.tok() != Tok::LBrace {
                        tag = Some(p.simple_stmt()?);
                    }
                }
            }
            Ok((init, tag))
        })?;
        self.want(Tok::LBrace)?;
        let mut cases = vec![];
        while *self.tok() != Tok::RBrace {
            let pos = self.pos();
            let exprs = if self.got_kw(Kw::Case) {
                Some(self.expr_list()?)
            } else if self.got_kw(Kw::Default) {
                None
            } else {
                return self.unexpected(", expected case or default or }");
            };
            self.want(Tok::Colon)?;
            let body = self.stmts()?;
            cases.push(CaseClause { pos, exprs, body });
        }
        self.want(Tok::RBrace)?;
        let guard = |e: &Expr| matches!(e.kind, ExprKind::TypeAssert(_, None));
        Ok(match tag {
            None => StmtKind::Switch { init, tag: None, cases },
            Some(Stmt { kind: StmtKind::Expr(e), .. }) if guard(&e) => {
                let ExprKind::TypeAssert(x, _) = e.kind else { unreachable!() };
                StmtKind::TypeSwitch { init, bind: None, x: *x, cases }
            }
            Some(Stmt { kind: StmtKind::Expr(e), .. }) => StmtKind::Switch { init, tag: Some(e), cases },
            Some(Stmt { kind: StmtKind::Define { mut lhs, mut rhs }, .. })
                if lhs.len() == 1 && rhs.len() == 1 && guard(&rhs[0]) && matches!(lhs[0].kind, ExprKind::Ident(_)) =>
            {
                let l = lhs.pop().unwrap();
                let ExprKind::Ident(name) = l.kind else { unreachable!() };
                let ExprKind::TypeAssert(x, _) = rhs.pop().unwrap().kind else { unreachable!() };
                StmtKind::TypeSwitch { init, bind: Some(Ident { pos: l.pos, name }), x: *x, cases }
            }
            Some(s) => return self.error(s.pos, "cannot use assignment or other statement as value"),
        })
    }

    fn select_stmt(&mut self) -> R<StmtKind> {
        self.next();
        self.want(Tok::LBrace)?;
        let mut cases = vec![];
        while *self.tok() != Tok::RBrace {
            let pos = self.pos();
            let comm = if self.got_kw(Kw::Case) {
                Some(Box::new(self.simple_stmt()?))
            } else if self.got_kw(Kw::Default) {
                None
            } else {
                return self.unexpected(", expected case or default or }");
            };
            self.want(Tok::Colon)?;
            let body = self.stmts()?;
            cases.push(CommClause { pos, comm, body });
        }
        self.want(Tok::RBrace)?;
        Ok(StmtKind::Select(cases))
    }
}

fn embedded_name(t: &Expr) -> Option<Ident> {
    match &t.kind {
        ExprKind::Ident(n) => Some(Ident { pos: t.pos, name: n.clone() }),
        ExprKind::Selector(_, s) => Some(s.clone()),
        ExprKind::Star(x) if !matches!(x.kind, ExprKind::Star(_)) => embedded_name(x),
        ExprKind::Index(x, _) => embedded_name(x),
        _ => None,
    }
}
