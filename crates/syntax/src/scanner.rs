//! Port of scanner.go and source.go. The scanner never fails: errors are
//! queued as events and scanning continues after them.

use crate::unicode::{is_digit, is_letter, is_print};
use crate::Pos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Tok {
    Eof, Name, Literal,
    /// A unary or binary operator other than `*` and `<-`.
    Operator,
    AssignOp, IncOp, Assign, Define, Arrow, Star,
    LParen, LBrack, LBrace, RParen, RBrack, RBrace, Comma, Semi, Colon, Dot, DotDotDot,
    Break, Case, Chan, Const, Continue, Default, Defer, Else, Fallthrough, For, Func, Go, Goto, If, Import,
    Interface, Map, Package, Range, Return, Select, Struct, Switch, Type, Var,
}

const KEYWORDS: [&str; 25] = [
    "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go",
    "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var",
];
const KEYWORD_TOKS: [Tok; 25] = {
    use Tok::*;
    [
        Break, Case, Chan, Const, Continue, Default, Defer, Else, Fallthrough, For, Func, Go, Goto, If, Import,
        Interface, Map, Package, Range, Return, Select, Struct, Switch, Type, Var,
    ]
};

impl Tok {
    pub fn is_keyword(self) -> bool {
        self as u8 >= Tok::Break as u8
    }
    pub fn text(self) -> &'static str {
        use Tok::*;
        match self {
            Eof => "EOF", Name => "name", Literal => "literal", Operator => "op", AssignOp => "op=", IncOp => "opop",
            Assign => "=", Define => ":=", Arrow => "<-", Star => "*", LParen => "(", LBrack => "[", LBrace => "{",
            RParen => ")", RBrack => "]", RBrace => "}", Comma => ",", Semi => ";", Colon => ":", Dot => ".",
            DotDotDot => "...",
            k => KEYWORDS[k as usize - Tok::Break as usize],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Not, Tilde, Add, Sub, Mul, Div, Rem, And, Or, Xor, AndNot, Shl, Shr, AndAnd, OrOr, Eql, Neq, Lss, Leq, Gtr, Geq,
}

impl Op {
    pub fn text(self) -> &'static str {
        use Op::*;
        match self {
            Not => "!", Tilde => "~", Add => "+", Sub => "-", Mul => "*", Div => "/", Rem => "%", And => "&", Or => "|",
            Xor => "^", AndNot => "&^", Shl => "<<", Shr => ">>", AndAnd => "&&", OrOr => "||", Eql => "==", Neq => "!=",
            Lss => "<", Leq => "<=", Gtr => ">", Geq => ">=",
        }
    }
    /// 0 for operators that are only unary.
    pub fn prec(self) -> u8 {
        use Op::*;
        match self {
            Not | Tilde => 0,
            OrOr => 1,
            AndAnd => 2,
            Eql | Neq | Lss | Leq | Gtr | Geq => 3,
            Add | Sub | Or | Xor => 4,
            Mul | Div | Rem | And | AndNot | Shl | Shr => 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LitKind { Int, Float, Imag, Rune, Str }

/// What the scanner encounters besides tokens, in source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Error(Pos, String),
    /// Offset of the comment and its length, including the markers but no final newline.
    Comment { start: usize, len: usize, blank: bool },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Comments {
    /// `//line`, `/*line`, `//go:` and `//export` comments.
    Directives,
    All,
}

pub struct Scanner<'a> {
    src: &'a [u8],
    base: Pos,
    mode: Comments,
    nlsemi: bool,
    /// Current character, or -1 at the end; it starts at `r - chw`.
    ch: i32,
    r: usize,
    chw: usize,

    // The current token.
    pub tok: Tok,
    /// Offset of the token.
    pub start: usize,
    end: usize,
    /// Only white space precedes the token on its line.
    pub blank: bool,
    pub op: Op,
    pub kind: LitKind,
    /// The literal had an error.
    pub bad: bool,
    semi: &'static str,
    pub events: Vec<Event>,
}

fn lower(ch: i32) -> i32 {
    ch | 0x20
}
fn is_ascii_letter(ch: i32) -> bool {
    (b'a' as i32..=b'z' as i32).contains(&lower(ch)) || ch == '_' as i32
}
fn is_decimal(ch: i32) -> bool {
    (b'0' as i32..=b'9' as i32).contains(&ch)
}
fn is_hex(ch: i32) -> bool {
    is_decimal(ch) || (b'a' as i32..=b'f' as i32).contains(&lower(ch))
}

/// Formats like `%#U`.
pub fn unicode_name(c: u32) -> String {
    match char::from_u32(c).filter(|_| is_print(c)) {
        Some(r) => format!("U+{c:04X} '{r}'"),
        None => format!("U+{c:04X}"),
    }
}

/// Formats like `%q` for a character.
pub fn quote_char(c: char) -> String {
    let s = match c {
        '\'' => "\\'".into(),
        '\\' => "\\\\".into(),
        _ => escape_char(c),
    };
    format!("'{s}'")
}
fn escape_char(c: char) -> String {
    match c {
        '\x07' => "\\a".into(), '\x08' => "\\b".into(), '\x0c' => "\\f".into(), '\n' => "\\n".into(),
        '\r' => "\\r".into(), '\t' => "\\t".into(), '\x0b' => "\\v".into(),
        c if is_print(c as u32) => c.to_string(),
        c if (c as u32) < 0x80 => format!("\\x{:02x}", c as u32),
        c if (c as u32) < 0x10000 => format!("\\u{:04x}", c as u32),
        c => format!("\\U{:08x}", c as u32),
    }
}
/// strconv.Quote.
pub fn quote(s: &[u8]) -> String {
    let mut out = String::from("\"");
    for chunk in s.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c => out.push_str(&escape_char(c)),
            }
        }
        chunk.invalid().iter().for_each(|b| out.push_str(&format!("\\x{b:02x}")));
    }
    out.push('"');
    out
}

/// Decodes the first character of non-empty `s`; `None` if it is not valid UTF-8.
fn decode(s: &[u8]) -> Option<(char, usize)> {
    let n = match s[0] {
        0..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    let c = std::str::from_utf8(s.get(..n)?).ok()?.chars().next()?;
    Some((c, n))
}

impl<'a> Scanner<'a> {
    /// `base` is the position of the first byte of `src`. Call `next` for the first token.
    pub fn new(src: &'a [u8], base: Pos, mode: Comments) -> Scanner<'a> {
        Scanner {
            src, base, mode, nlsemi: false, ch: ' ' as i32, r: 0, chw: 0, tok: Tok::Eof, start: 0, end: 0, blank: true,
            op: Op::Not, kind: LitKind::Int, bad: false, semi: "", events: vec![],
        }
    }
    /// Position of the current token.
    pub fn pos(&self) -> Pos {
        self.base + self.start as Pos
    }
    /// Text of the token; literals may be malformed if `bad`.
    pub fn lit(&self) -> &'a [u8] {
        &self.src[self.start..self.end]
    }
    /// "semicolon", "newline" or "EOF" if the token is `Semi`.
    pub fn semi(&self) -> &'static str {
        self.semi
    }
    /// Makes the rest of the file disappear.
    pub fn stop(&mut self) {
        (self.r, self.chw, self.ch) = (self.src.len(), 0, -1);
        (self.tok, self.nlsemi, self.start, self.end) = (Tok::Eof, false, self.src.len(), self.src.len());
    }

    // ---- characters

    /// Offset of the current character.
    fn off(&self) -> usize {
        self.r - self.chw
    }
    fn error_at(&mut self, off: usize, msg: impl Into<String>) {
        self.events.push(Event::Error(self.base + off as Pos, msg.into()));
    }
    fn error(&mut self, msg: impl Into<String>) {
        self.error_at(self.off(), msg);
    }
    fn at(&self, c: u8) -> bool {
        self.ch == c as i32
    }
    fn nextch(&mut self) {
        loop {
            let Some(&b) = self.src.get(self.r) else {
                (self.ch, self.chw) = (-1, 0);
                return;
            };
            if b != 0 && b < 0x80 {
                (self.ch, self.chw) = (b as i32, 1);
                self.r += 1;
                return;
            }
            match decode(&self.src[self.r..]) {
                Some((c, n)) => {
                    self.r += n;
                    (self.ch, self.chw) = (c as i32, n);
                    if b == 0 {
                        self.error("invalid NUL character");
                    } else if c == '\u{feff}' {
                        // Only allowed as the first character.
                        if self.off() > 0 {
                            self.error("invalid BOM in the middle of the file");
                        }
                    } else {
                        return;
                    }
                }
                None => {
                    self.r += 1;
                    self.chw = 1;
                    self.error("invalid UTF-8 encoding");
                }
            }
        }
    }

    // ---- tokens

    pub fn next(&mut self) {
        self.scan();
        self.end = self.off();
    }
    fn scan(&mut self) {
        let nlsemi = std::mem::replace(&mut self.nlsemi, false);
        loop {
            let from = self.off();
            while self.at(b' ') || self.at(b'\t') || self.at(b'\r') || (self.at(b'\n') && !nlsemi) {
                self.nextch();
            }
            self.start = self.off();
            let line_start = from == 0 || self.src[from - 1] == b'\n';
            self.blank = line_start || self.src[from..self.start].contains(&b'\n');
            if is_ascii_letter(self.ch) || (self.ch >= 0x80 && self.at_ident_char(true)) {
                self.nextch();
                return self.ident();
            }
            if self.ch < 0 {
                if nlsemi {
                    self.semi = "EOF";
                    self.tok = Tok::Semi;
                } else {
                    self.tok = Tok::Eof;
                }
                return;
            }
            let c = self.ch as u8;
            match c {
                b'0'..=b'9' => return self.number(false),
                b'"' => return self.std_string(),
                b'`' => return self.raw_string(),
                b'\'' => return self.rune(),
                _ => {}
            }
            let first = self.ch as u32;
            self.nextch();
            match c {
                b'\n' => {
                    self.semi = "newline";
                    self.tok = Tok::Semi;
                }
                b'(' => self.tok = Tok::LParen,
                b'[' => self.tok = Tok::LBrack,
                b'{' => self.tok = Tok::LBrace,
                b',' => self.tok = Tok::Comma,
                b';' => {
                    self.semi = "semicolon";
                    self.tok = Tok::Semi;
                }
                b')' | b']' | b'}' => {
                    self.nlsemi = true;
                    self.tok = match c { b')' => Tok::RParen, b']' => Tok::RBrack, _ => Tok::RBrace };
                }
                b':' => self.tok = if self.got(b'=') { Tok::Define } else { Tok::Colon },
                b'.' => {
                    if is_decimal(self.ch) {
                        return self.number(true);
                    }
                    self.tok = Tok::Dot;
                    if self.at(b'.') && self.src.get(self.r) == Some(&b'.') {
                        self.nextch();
                        self.nextch();
                        self.tok = Tok::DotDotDot;
                    }
                }
                b'+' | b'-' => {
                    let op = if c == b'+' { Op::Add } else { Op::Sub };
                    if self.got(c) {
                        self.op = op;
                        self.nlsemi = true;
                        self.tok = Tok::IncOp;
                    } else {
                        self.assign_op(op);
                    }
                }
                b'*' => {
                    self.op = Op::Mul;
                    self.tok = if self.got(b'=') { Tok::AssignOp } else { Tok::Star };
                }
                b'/' => {
                    if self.got(b'/') {
                        self.line_comment();
                        continue;
                    }
                    if self.got(b'*') {
                        self.full_comment();
                        if nlsemi && self.src[self.start..self.off()].contains(&b'\n') {
                            // A comment with several lines acts like a newline.
                            self.semi = "newline";
                            self.tok = Tok::Semi;
                            return;
                        }
                        continue;
                    }
                    self.assign_op(Op::Div);
                }
                b'%' => self.assign_op(Op::Rem),
                b'&' => {
                    if self.got(b'&') {
                        self.operator(Op::AndAnd);
                    } else if self.got(b'^') {
                        self.assign_op(Op::AndNot);
                    } else {
                        self.assign_op(Op::And);
                    }
                }
                b'|' if self.got(b'|') => self.operator(Op::OrOr),
                b'|' => self.assign_op(Op::Or),
                b'^' => self.assign_op(Op::Xor),
                b'<' if self.got(b'=') => self.operator(Op::Leq),
                b'<' if self.got(b'<') => self.assign_op(Op::Shl),
                b'<' if self.got(b'-') => self.tok = Tok::Arrow,
                b'<' => self.operator(Op::Lss),
                b'>' if self.got(b'=') => self.operator(Op::Geq),
                b'>' if self.got(b'>') => self.assign_op(Op::Shr),
                b'>' => self.operator(Op::Gtr),
                b'=' if self.got(b'=') => self.operator(Op::Eql),
                b'=' => self.tok = Tok::Assign,
                b'!' if self.got(b'=') => self.operator(Op::Neq),
                b'!' => self.operator(Op::Not),
                b'~' => self.operator(Op::Tilde),
                _ => {
                    self.error_at(self.start, format!("invalid character {}", unicode_name(first)));
                    continue;
                }
            }
            return;
        }
    }

    fn got(&mut self, c: u8) -> bool {
        let g = self.at(c);
        if g {
            self.nextch();
        }
        g
    }
    fn operator(&mut self, op: Op) {
        self.op = op;
        self.tok = Tok::Operator;
    }
    fn assign_op(&mut self, op: Op) {
        self.op = op;
        self.tok = if self.got(b'=') { Tok::AssignOp } else { Tok::Operator };
    }

    fn ident(&mut self) {
        while is_ascii_letter(self.ch) || is_decimal(self.ch) {
            self.nextch();
        }
        if self.ch >= 0x80 {
            while self.at_ident_char(false) {
                self.nextch();
            }
        }
        self.end = self.off();
        if let Some(i) = KEYWORDS.iter().position(|k| k.as_bytes() == self.lit()) {
            self.tok = KEYWORD_TOKS[i];
            self.nlsemi = matches!(self.tok, Tok::Break | Tok::Continue | Tok::Fallthrough | Tok::Return);
            return;
        }
        self.nlsemi = true;
        self.tok = Tok::Name;
    }

    /// Invalid characters outside ASCII are taken as part of the identifier after a complaint.
    fn at_ident_char(&mut self, first: bool) -> bool {
        let Some(c) = u32::try_from(self.ch).ok().and_then(char::from_u32) else { return false };
        if is_letter(c) || c == '_' {
            return true;
        }
        if is_digit(c) {
            if first {
                self.error(format!("identifier cannot begin with digit {}", unicode_name(c as u32)));
            }
            return true;
        }
        if self.ch >= 0x80 {
            self.error(format!("invalid character {} in identifier", unicode_name(c as u32)));
            return true;
        }
        false
    }

    fn set_lit(&mut self, kind: LitKind, ok: bool) {
        self.nlsemi = true;
        self.tok = Tok::Literal;
        self.end = self.off();
        self.kind = kind;
        self.bad = !ok;
    }

    /// Accepts digits and `_`. Returns bit 0 if there were digits, bit 1 if there were
    /// separators. Records the offset of the first digit too large for the base.
    fn digits(&mut self, base: i32, invalid: &mut Option<usize>) -> u8 {
        let mut digsep = 0;
        while self.at(b'_') || (if base <= 10 { is_decimal(self.ch) } else { is_hex(self.ch) }) {
            if self.at(b'_') {
                digsep |= 2;
            } else {
                digsep |= 1;
                if base <= 10 && self.ch >= '0' as i32 + base && invalid.is_none() {
                    *invalid = Some(self.off());
                }
            }
            self.nextch();
        }
        digsep
    }

    fn number(&mut self, mut seen_point: bool) {
        let mut ok = true;
        let mut kind = LitKind::Int;
        let (mut base, mut prefix) = (10, 0);
        let (mut digsep, mut invalid) = (0, None);

        if !seen_point {
            if self.got(b'0') {
                (base, prefix) = match u8::try_from(lower(self.ch)).unwrap_or(0) {
                    b'x' => (16, b'x'),
                    b'o' => (8, b'o'),
                    b'b' => (2, b'b'),
                    _ => (8, b'0'),
                };
                if prefix == b'0' {
                    digsep = 1;
                } else {
                    self.nextch();
                }
            }
            digsep |= self.digits(base, &mut invalid);
            if self.at(b'.') {
                if prefix == b'o' || prefix == b'b' {
                    self.error(format!("invalid radix point in {} literal", base_name(base)));
                    ok = false;
                }
                self.nextch();
                seen_point = true;
            }
        }
        if seen_point {
            kind = LitKind::Float;
            digsep |= self.digits(base, &mut invalid);
        }
        if digsep & 1 == 0 && ok {
            self.error(format!("{} literal has no digits", base_name(base)));
            ok = false;
        }

        let e = lower(self.ch);
        if e == 'e' as i32 || e == 'p' as i32 {
            if ok {
                let wanted = if e == 'e' as i32 && prefix != 0 && prefix != b'0' {
                    Some("decimal")
                } else if e == 'p' as i32 && prefix != b'x' {
                    Some("hexadecimal")
                } else {
                    None
                };
                if let Some(w) = wanted {
                    self.error(format!("'{}' exponent requires {w} mantissa", self.ch as u8 as char));
                    ok = false;
                }
            }
            self.nextch();
            kind = LitKind::Float;
            if self.at(b'+') || self.at(b'-') {
                self.nextch();
            }
            digsep = self.digits(10, &mut None) | digsep & 2;
            if digsep & 1 == 0 && ok {
                self.error("exponent has no digits");
                ok = false;
            }
        } else if prefix == b'x' && kind == LitKind::Float && ok {
            self.error("hexadecimal mantissa requires a 'p' exponent");
            ok = false;
        }
        if self.got(b'i') {
            kind = LitKind::Imag;
        }
        self.set_lit(kind, ok);

        if let (LitKind::Int, Some(i), true) = (kind, invalid, ok) {
            self.error_at(i, format!("invalid digit '{}' in {} literal", self.src[i] as char, base_name(base)));
            ok = false;
        }
        if digsep & 2 != 0 && ok {
            if let Some(i) = invalid_sep(self.lit()) {
                self.error_at(self.start + i, "'_' must separate successive digits");
                ok = false;
            }
        }
        self.bad = !ok;
    }

    fn rune(&mut self) {
        let mut ok = true;
        self.nextch();
        let mut n = 0;
        loop {
            if self.at(b'\'') {
                if ok && n == 0 {
                    self.error("empty rune literal or unescaped '");
                    ok = false;
                } else if ok && n != 1 {
                    self.error_at(self.start, "more than one character in rune literal");
                    ok = false;
                }
                self.nextch();
                break;
            }
            if self.at(b'\n') {
                if ok {
                    self.error("newline in rune literal");
                    ok = false;
                }
                break;
            }
            if self.ch < 0 {
                if ok {
                    self.error_at(self.start, "rune literal not terminated");
                    ok = false;
                }
                break;
            }
            if self.got(b'\\') {
                ok &= self.escape(b'\'');
            } else {
                self.nextch();
            }
            n += 1;
        }
        self.set_lit(LitKind::Rune, ok);
    }

    fn std_string(&mut self) {
        let mut ok = true;
        self.nextch();
        loop {
            if self.got(b'"') {
                break;
            }
            if self.at(b'\n') {
                self.error("newline in string");
                ok = false;
                break;
            }
            if self.ch < 0 {
                self.error_at(self.start, "string not terminated");
                ok = false;
                break;
            }
            if self.got(b'\\') {
                ok &= self.escape(b'"');
            } else {
                self.nextch();
            }
        }
        self.set_lit(LitKind::Str, ok);
    }

    fn raw_string(&mut self) {
        let mut ok = true;
        self.nextch();
        while !self.got(b'`') {
            if self.ch < 0 {
                self.error_at(self.start, "string not terminated");
                ok = false;
                break;
            }
            self.nextch();
        }
        self.set_lit(LitKind::Str, ok);
    }

    /// After the backslash. Returns whether the escape is valid; at the end of the
    /// file it is, because the caller complains.
    fn escape(&mut self, quote: u8) -> bool {
        let (n, base) = match u8::try_from(self.ch).unwrap_or(0) {
            c if c == quote || b"abfnrtv\\".contains(&c) => {
                self.nextch();
                return true;
            }
            b'0'..=b'7' => (3, 8),
            b'x' => (2, 16),
            b'u' => (4, 16),
            b'U' => (8, 16),
            _ => {
                if self.ch < 0 {
                    return true;
                }
                self.error("unknown escape");
                return false;
            }
        };
        if base == 16 {
            self.nextch();
        }
        let mut x = 0u32;
        for _ in 0..n {
            if self.ch < 0 {
                return true;
            }
            let c = char::from_u32(self.ch as u32).unwrap_or('\0');
            let Some(d) = c.to_digit(base) else {
                self.error(format!("invalid character {} in {} escape", quote_char(c), base_name(base as i32)));
                return false;
            };
            x = x.wrapping_mul(base).wrapping_add(d);
            self.nextch();
        }
        if base == 8 && x > 255 {
            self.error(format!("octal escape value {x} > 255"));
            return false;
        }
        if char::from_u32(x).is_none() {
            self.error(format!("escape is invalid Unicode code point {}", unicode_name(x)));
            return false;
        }
        true
    }

    // ---- comments

    fn comment(&mut self) {
        let (start, len) = (self.start, self.off() - self.start);
        self.events.push(Event::Comment { start, len, blank: self.blank });
    }
    fn line_comment(&mut self) {
        // The newline is left for the semicolon logic.
        while self.ch >= 0 && !self.at(b'\n') {
            self.nextch();
        }
        let text = &self.src[self.start + 2..self.off()];
        if self.mode == Comments::All || [&b"go:"[..], b"line ", b"export "].iter().any(|p| text.starts_with(p)) {
            self.comment();
        }
    }
    fn full_comment(&mut self) {
        loop {
            if self.ch < 0 {
                self.error_at(self.start, "comment not terminated");
                return;
            }
            let star = self.at(b'*');
            self.nextch();
            if star && self.got(b'/') {
                break;
            }
        }
        if self.mode == Comments::All || self.src[self.start + 2..].starts_with(b"line ") {
            self.comment();
        }
    }
}

fn base_name(base: i32) -> &'static str {
    match base {
        2 => "binary",
        8 => "octal",
        10 => "decimal",
        _ => "hexadecimal",
    }
}

/// The index of the first misplaced separator of a number.
fn invalid_sep(x: &[u8]) -> Option<usize> {
    let mut x1 = b' ';
    // The previous character: '_', '0' for any digit, or '.' for anything else.
    let mut d = b'.';
    let mut i = 0;
    // A prefix counts as a digit.
    if x.len() >= 2 && x[0] == b'0' {
        x1 = x[1] | 0x20;
        if matches!(x1, b'x' | b'o' | b'b') {
            d = b'0';
            i = 2;
        }
    }
    while i < x.len() {
        let p = d;
        d = x[i];
        if d == b'_' {
            if p != b'0' {
                return Some(i);
            }
        } else if d.is_ascii_digit() || (x1 == b'x' && d.is_ascii_hexdigit()) {
            d = b'0';
        } else {
            if p == b'_' {
                return Some(i - 1);
            }
            d = b'.';
        }
        i += 1;
    }
    (d == b'_').then(|| x.len() - 1)
}

/// The bytes denoted by a valid string literal.
pub fn unquote(lit: &[u8]) -> Vec<u8> {
    if lit.len() < 2 {
        return vec![];
    }
    let body = &lit[1..lit.len() - 1];
    if lit[0] == b'`' {
        return body.iter().copied().filter(|b| *b != b'\r').collect();
    }
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        if body[i] != b'\\' {
            out.push(body[i]);
            i += 1;
            continue;
        }
        let (v, n, byte) = unescape(&body[i + 1..]);
        i += 1 + n;
        if byte {
            out.push(v as u8);
        } else {
            out.extend_from_slice(char::from_u32(v).unwrap_or('\u{fffd}').encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    out
}

/// The value of a valid rune literal.
pub fn unquote_char(lit: &[u8]) -> u32 {
    match lit.get(1) {
        Some(b'\\') => unescape(&lit[2..]).0,
        Some(_) => String::from_utf8_lossy(&lit[1..]).chars().next().map_or(0, |c| c as u32),
        None => 0,
    }
}

/// Value and length of the escape after a backslash, and whether it denotes a byte.
fn unescape(s: &[u8]) -> (u32, usize, bool) {
    let (skip, n, base) = match s.first() {
        Some(b'a') => return (7, 1, false),
        Some(b'b') => return (8, 1, false),
        Some(b'f') => return (12, 1, false),
        Some(b'n') => return (10, 1, false),
        Some(b'r') => return (13, 1, false),
        Some(b't') => return (9, 1, false),
        Some(b'v') => return (11, 1, false),
        Some(b'x') => (1, 2, 16),
        Some(b'u') => (1, 4, 16),
        Some(b'U') => (1, 8, 16),
        Some(b'0'..=b'7') => (0, 3, 8),
        Some(c) => return (*c as u32, 1, false),
        None => return (0, 0, false),
    };
    let digits = &s[skip..s.len().min(skip + n)];
    let v = digits.iter().fold(0u32, |v, d| v.wrapping_mul(base).wrapping_add((*d as char).to_digit(base).unwrap_or(0)));
    (v, skip + digits.len(), n <= 3)
}
