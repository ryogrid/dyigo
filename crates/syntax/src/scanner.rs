//! Turns a file into a vector of tokens, inserting semicolons.

use crate::ast::{BinOp, Directive};
use crate::{Error, Pos};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Eof,
    Ident(String),
    Int(String),
    Float(String),
    Imag(String),
    Char(u32),
    Str(Vec<u8>),
    /// A binary operator other than `*`, `<-`.
    Op(BinOp),
    OpAssign(BinOp),
    Star, Not, Tilde, Arrow, Assign, Define, Inc, Dec,
    LParen, RParen, LBrack, RBrack, LBrace, RBrace, Comma, Colon, Dot, DotDotDot,
    /// The text is "semicolon", "newline" or "EOF".
    Semi(&'static str),
    Kw(Kw),
}

macro_rules! keywords {
    ($($v:ident $s:literal),*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Kw { $($v),* }
        impl Kw {
            fn lookup(s: &str) -> Option<Kw> { match s { $($s => Some(Kw::$v),)* _ => None } }
            pub fn text(self) -> &'static str { match self { $(Kw::$v => $s),* } }
        }
    };
}
keywords! {
    Break "break", Case "case", Chan "chan", Const "const", Continue "continue", Default "default",
    Defer "defer", Else "else", Fallthrough "fallthrough", For "for", Func "func", Go "go", Goto "goto",
    If "if", Import "import", Interface "interface", Map "map", Package "package", Range "range",
    Return "return", Select "select", Struct "struct", Switch "switch", Type "type", Var "var"
}

pub struct Scanned {
    pub toks: Vec<(Pos, Tok)>,
    pub directives: Vec<Directive>,
}

struct Scanner<'a> {
    src: &'a [u8],
    i: usize,
    base: Pos,
    toks: Vec<(Pos, Tok)>,
    directives: Vec<Directive>,
}

pub fn scan(src: &[u8], base: Pos) -> Result<Scanned, Error> {
    let mut s = Scanner { src, i: 0, base, toks: vec![], directives: vec![] };
    if src.starts_with(b"\xef\xbb\xbf") {
        s.i = 3;
    }
    s.run()?;
    Ok(Scanned { toks: s.toks, directives: s.directives })
}

type R<T> = Result<T, Error>;

impl Scanner<'_> {
    fn err<T>(&self, at: usize, msg: impl Into<String>) -> R<T> {
        Err(Error { pos: self.base + at as Pos, msg: msg.into() })
    }
    fn peek(&self, n: usize) -> u8 {
        *self.src.get(self.i + n).unwrap_or(&0)
    }
    /// Decodes the character at the cursor.
    fn rune(&self) -> R<(char, usize)> {
        let rest = &self.src[self.i..];
        let n = match rest[0] {
            0 => return self.err(self.i, "invalid NUL character"),
            0..=0x7f => return Ok((rest[0] as char, 1)),
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            _ => 4,
        };
        match rest.get(..n).and_then(|b| std::str::from_utf8(b).ok()).and_then(|s| s.chars().next()) {
            Some('\u{feff}') => self.err(self.i, "invalid BOM in the middle of the file"),
            Some(c) => Ok((c, n)),
            None => self.err(self.i, "invalid UTF-8 encoding"),
        }
    }
    fn needs_semi(&self) -> bool {
        use Tok::*;
        matches!(
            self.toks.last(),
            Some((_, Ident(_) | Int(_) | Float(_) | Imag(_) | Char(_) | Str(_) | Inc | Dec | RParen | RBrack | RBrace
                | Kw(self::Kw::Break | self::Kw::Continue | self::Kw::Fallthrough | self::Kw::Return)))
        )
    }

    fn run(&mut self) -> R<()> {
        loop {
            while matches!(self.peek(0), b' ' | b'\t' | b'\r') && self.i < self.src.len() {
                self.i += 1;
            }
            let start = self.i;
            let pos = self.base + start as Pos;
            if start >= self.src.len() {
                if self.needs_semi() {
                    self.toks.push((pos, Tok::Semi("EOF")));
                }
                self.toks.push((pos, Tok::Eof));
                return Ok(());
            }
            let c = self.src[start];
            if c == b'\n' {
                if self.needs_semi() {
                    self.toks.push((pos, Tok::Semi("newline")));
                }
                self.i += 1;
                continue;
            }
            if c == b'/' && self.peek(1) == b'/' {
                while self.i < self.src.len() && self.src[self.i] != b'\n' {
                    self.i += 1;
                }
                let text = &self.src[start..self.i];
                if text.starts_with(b"//go:") || text.starts_with(b"//line ") || text.starts_with(b"//export ") {
                    let text = String::from_utf8_lossy(text).trim_end().to_string();
                    self.directives.push(Directive { pos, text });
                }
                continue;
            }
            if c == b'/' && self.peek(1) == b'*' {
                self.i += 2;
                let mut newline = false;
                loop {
                    if self.i + 1 >= self.src.len() {
                        return self.err(start, "comment not terminated");
                    }
                    if self.peek(0) == b'*' && self.peek(1) == b'/' {
                        break;
                    }
                    newline |= self.peek(0) == b'\n';
                    self.i += 1;
                }
                self.i += 2;
                if newline && self.needs_semi() {
                    self.toks.push((pos, Tok::Semi("newline")));
                }
                continue;
            }
            let t = self.token()?;
            self.toks.push((pos, t));
        }
    }

    fn token(&mut self) -> R<Tok> {
        let c = self.src[self.i];
        match c {
            b'0'..=b'9' => return self.number(),
            b'.' if self.peek(1).is_ascii_digit() => return self.number(),
            b'"' => return self.string(),
            b'`' => return self.raw_string(),
            b'\'' => return self.char_lit(),
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80.. => return self.ident(),
            _ => {}
        }
        use BinOp as B;
        // Longest match first.
        const TABLE: &[(&str, Tok)] = &[
            ("<<=", Tok::OpAssign(B::Shl)), (">>=", Tok::OpAssign(B::Shr)), ("&^=", Tok::OpAssign(B::AndNot)),
            ("...", Tok::DotDotDot),
            ("&&", Tok::Op(B::LAnd)), ("||", Tok::Op(B::LOr)), ("<-", Tok::Arrow), ("++", Tok::Inc), ("--", Tok::Dec),
            ("==", Tok::Op(B::Eq)), ("!=", Tok::Op(B::Ne)), ("<=", Tok::Op(B::Le)), (">=", Tok::Op(B::Ge)),
            (":=", Tok::Define), ("+=", Tok::OpAssign(B::Add)), ("-=", Tok::OpAssign(B::Sub)),
            ("*=", Tok::OpAssign(B::Mul)), ("/=", Tok::OpAssign(B::Div)), ("%=", Tok::OpAssign(B::Rem)),
            ("&=", Tok::OpAssign(B::And)), ("|=", Tok::OpAssign(B::Or)), ("^=", Tok::OpAssign(B::Xor)),
            ("<<", Tok::Op(B::Shl)), (">>", Tok::Op(B::Shr)), ("&^", Tok::Op(B::AndNot)),
            ("+", Tok::Op(B::Add)), ("-", Tok::Op(B::Sub)), ("*", Tok::Star), ("/", Tok::Op(B::Div)),
            ("%", Tok::Op(B::Rem)), ("&", Tok::Op(B::And)), ("|", Tok::Op(B::Or)), ("^", Tok::Op(B::Xor)),
            ("<", Tok::Op(B::Lt)), (">", Tok::Op(B::Gt)), ("=", Tok::Assign), ("!", Tok::Not), ("~", Tok::Tilde),
            ("(", Tok::LParen), (")", Tok::RParen), ("[", Tok::LBrack), ("]", Tok::RBrack), ("{", Tok::LBrace),
            ("}", Tok::RBrace), (",", Tok::Comma), (";", Tok::Semi("semicolon")), (":", Tok::Colon), (".", Tok::Dot),
        ];
        for (s, t) in TABLE {
            if self.src[self.i..].starts_with(s.as_bytes()) {
                self.i += s.len();
                return Ok(t.clone());
            }
        }
        self.err(self.i, format!("invalid character U+{:04X}{}", c, if c.is_ascii_graphic() { format!(" '{}'", c as char) } else { String::new() }))
    }

    fn ident(&mut self) -> R<Tok> {
        let start = self.i;
        while self.i < self.src.len() {
            let c = self.src[self.i];
            if c.is_ascii_alphanumeric() || c == b'_' {
                self.i += 1;
            } else if c >= 0x80 {
                let (r, n) = self.rune()?;
                if r.is_alphabetic() || (r.is_numeric() && self.i > start) {
                    self.i += n;
                } else if self.i == start {
                    return self.err(start, format!("invalid character U+{:04X} '{}'", r as u32, r));
                } else {
                    return self.err(self.i, format!("invalid character U+{:04X} '{}' in identifier", r as u32, r));
                }
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.src[start..self.i]).unwrap();
        Ok(Kw::lookup(s).map(Tok::Kw).unwrap_or_else(|| Tok::Ident(s.to_string())))
    }

    /// Consumes digits and underscores; hexadecimal digits if `hex`.
    fn digits(&mut self, hex: bool) -> usize {
        let start = self.i;
        while self.peek(0) == b'_' || self.peek(0).is_ascii_digit() || (hex && self.peek(0).is_ascii_hexdigit()) {
            self.i += 1;
        }
        self.src[start..self.i].iter().filter(|b| **b != b'_').count()
    }

    fn number(&mut self) -> R<Tok> {
        let start = self.i;
        let (mut radix, mut name) = (10, "decimal");
        if self.peek(0) == b'0' {
            match self.peek(1) | 0x20 {
                b'x' => (radix, name) = (16, "hexadecimal"),
                b'o' => (radix, name) = (8, "octal"),
                b'b' => (radix, name) = (2, "binary"),
                _ => {}
            }
        }
        let prefixed = radix != 10;
        if prefixed {
            self.i += 2;
        }
        let mut n = self.digits(radix == 16);
        let mut float = false;
        if self.peek(0) == b'.' {
            if prefixed && radix != 16 {
                return self.err(self.i, format!("invalid radix point in {name} literal"));
            }
            float = true;
            self.i += 1;
            n += self.digits(radix == 16);
        }
        if n == 0 {
            return self.err(start, format!("{name} literal has no digits"));
        }
        let e = self.peek(0) | 0x20;
        if (e == b'e' && !prefixed) || (e == b'p' && radix == 16) {
            float = true;
            self.i += 1;
            if matches!(self.peek(0), b'+' | b'-') {
                self.i += 1;
            }
            if self.digits(false) == 0 {
                return self.err(start, "exponent has no digits");
            }
        } else if e == b'p' {
            return self.err(self.i, "'p' exponent requires hexadecimal mantissa");
        } else if e == b'e' && prefixed {
            return self.err(self.i, "'e' exponent requires decimal mantissa");
        } else if float && radix == 16 {
            return self.err(start, "hexadecimal mantissa requires a 'p' exponent");
        }
        let text = std::str::from_utf8(&self.src[start..self.i]).unwrap().to_string();
        let bad_sep = text.ends_with('_') || text.contains("__") || text.contains("_.") || text.contains("._")
            || (text.contains('_') && !prefixed && text.starts_with("_"));
        if bad_sep {
            return self.err(start, "'_' must separate successive digits");
        }
        if self.peek(0) == b'i' {
            self.i += 1;
            return Ok(Tok::Imag(text));
        }
        if float {
            return Ok(Tok::Float(text));
        }
        let limit = if prefixed { radix } else if text.starts_with('0') && text.len() > 1 { 8 } else { 10 };
        let body = if prefixed { &text[2..] } else { &text[..] };
        if let Some(d) = body.chars().find(|c| *c != '_' && c.to_digit(16).unwrap() >= limit) {
            let name = if limit == 8 { "octal" } else { name };
            let at = start + text.len() - body.len() + body.find(d).unwrap();
            return self.err(at, format!("invalid digit '{d}' in {name} literal"));
        }
        Ok(Tok::Int(text))
    }

    /// Parses an escape after the backslash. `Err(byte)` style values below 256
    /// from `\x` and octal escapes are bytes rather than characters.
    fn escape(&mut self, quote: u8) -> R<(u32, bool)> {
        let start = self.i - 1;
        let c = self.peek(0);
        self.i += 1;
        let simple = match c {
            b'a' => 7, b'b' => 8, b'f' => 12, b'n' => 10, b'r' => 13, b't' => 9, b'v' => 11, b'\\' => 92,
            _ if c == quote => quote as u32,
            _ => {
                let (n, base) = match c {
                    b'0'..=b'7' => { self.i -= 1; (3, 8) }
                    b'x' => (2, 16),
                    b'u' => (4, 16),
                    b'U' => (8, 16),
                    _ => return self.err(start, "unknown escape"),
                };
                let mut v = 0u32;
                for _ in 0..n {
                    let Some(d) = (self.peek(0) as char).to_digit(base) else {
                        let kind = if base == 8 { "octal" } else { "hex" };
                        return self.err(self.i, format!("invalid character {:?} in {kind} escape", self.peek(0) as char));
                    };
                    v = v.wrapping_mul(base).wrapping_add(d);
                    self.i += 1;
                }
                if n <= 3 {
                    if v > 255 {
                        return self.err(start, format!("octal escape value {v} > 255"));
                    }
                    return Ok((v, true));
                }
                if char::from_u32(v).is_none() {
                    return self.err(start, format!("escape is invalid Unicode code point U+{v:04X}"));
                }
                v
            }
        };
        Ok((simple, false))
    }

    fn string(&mut self) -> R<Tok> {
        let start = self.i;
        self.i += 1;
        let mut out = vec![];
        loop {
            if self.i >= self.src.len() {
                return self.err(start, "string not terminated");
            }
            match self.src[self.i] {
                b'"' => {
                    self.i += 1;
                    return Ok(Tok::Str(out));
                }
                b'\n' => return self.err(self.i, "newline in string"),
                b'\\' => {
                    self.i += 1;
                    match self.escape(b'"')? {
                        (v, true) => out.push(v as u8),
                        (v, false) => out.extend(char::from_u32(v).unwrap().to_string().bytes()),
                    }
                }
                _ => {
                    let (_, n) = self.rune()?;
                    out.extend(&self.src[self.i..self.i + n]);
                    self.i += n;
                }
            }
        }
    }

    fn raw_string(&mut self) -> R<Tok> {
        let start = self.i;
        self.i += 1;
        let mut out = vec![];
        while self.i < self.src.len() {
            match self.src[self.i] {
                b'`' => {
                    self.i += 1;
                    return Ok(Tok::Str(out));
                }
                b'\r' => self.i += 1,
                _ => {
                    let (_, n) = self.rune()?;
                    out.extend(&self.src[self.i..self.i + n]);
                    self.i += n;
                }
            }
        }
        self.err(start, "string not terminated")
    }

    fn char_lit(&mut self) -> R<Tok> {
        let start = self.i;
        self.i += 1;
        let v = match self.peek(0) {
            b'\'' => return self.err(start, "empty rune literal or unescaped ' in rune literal"),
            b'\n' => return self.err(self.i, "newline in rune literal"),
            0 if self.i >= self.src.len() => return self.err(start, "rune literal not terminated"),
            b'\\' => {
                self.i += 1;
                self.escape(b'\'')?.0
            }
            _ => {
                let (r, n) = self.rune()?;
                self.i += n;
                r as u32
            }
        };
        if self.peek(0) != b'\'' {
            return self.err(start, "more than one character in rune literal");
        }
        self.i += 1;
        Ok(Tok::Char(v))
    }
}
