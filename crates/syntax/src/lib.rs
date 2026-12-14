//! Scanner, AST and parser. Oracle: reference/go/src/cmd/compile/internal/syntax.

pub mod ast;
pub mod branches;
pub mod constraint;
pub mod hash;
pub mod line;
pub mod parser;
pub mod printer;
pub mod scanner;
pub mod unicode;

pub use parser::parse;

use std::fmt;

/// A byte offset into the concatenation of all files of a `SourceMap`. 0 is no position.
pub type Pos = u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub pos: Pos,
    pub msg: String,
}

struct SourceFile {
    name: String,
    src: Vec<u8>,
    base: Pos,
    line_starts: Vec<u32>,
    /// Bases set by line directives, in source order.
    line_bases: Vec<line::LineBase>,
}

pub struct SourceMap {
    files: Vec<SourceFile>,
    next: Pos,
}

impl Default for SourceMap {
    fn default() -> SourceMap {
        SourceMap { files: vec![], next: 1 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub file: String,
    /// 0 if the position is unknown.
    pub line: usize,
    /// In bytes from 1; 0 after a line directive without a column.
    pub col: usize,
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match (self.line, self.col) {
            (0, _) if self.file.is_empty() => write!(f, "<unknown position>"),
            (0, _) => write!(f, "{}", self.file),
            (l, 0) => write!(f, "{}:{l}", self.file),
            (l, c) => write!(f, "{}:{l}:{c}", self.file),
        }
    }
}

impl SourceMap {
    /// Registers a file and returns the position of its first byte.
    pub fn add(&mut self, name: &str, src: &[u8]) -> Pos {
        let base = self.next;
        let mut line_starts = vec![0];
        line_starts.extend(src.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i as u32 + 1));
        let line_bases = line::line_bases(name, src);
        self.next = u32::try_from(src.len() + 1).ok().and_then(|n| base.checked_add(n)).expect("more than 4 GiB of source");
        self.files.push(SourceFile { name: name.to_string(), src: src.to_vec(), base, line_starts, line_bases });
        base
    }

    /// The file containing `pos` and the offset in it.
    fn find(&self, pos: Pos) -> Option<(&SourceFile, u32)> {
        let i = self.files.partition_point(|f| f.base <= pos).checked_sub(1)?;
        Some((&self.files[i], pos - self.files[i].base))
    }

    /// The position as changed by line directives, for messages.
    pub fn position(&self, pos: Pos) -> Position {
        let Some((f, off)) = self.find(pos) else { return Position::default() };
        let (line, col) = f.line_col(off);
        let Some(b) = f.line_bases.partition_point(|b| b.off <= off).checked_sub(1).map(|i| &f.line_bases[i]) else {
            return Position { file: f.name.clone(), line, col };
        };
        let (bline, bcol) = f.line_col(b.off);
        let col = match b.col {
            0 => 0,
            c if line == bline => c + (col - bcol),
            _ => col,
        };
        Position { file: b.file.clone(), line: b.line + (line - bline), col }
    }

    /// The position in the actual file, ignoring line directives.
    pub fn absolute_position(&self, pos: Pos) -> Position {
        let Some((f, off)) = self.find(pos) else { return Position::default() };
        let (line, col) = f.line_col(off);
        Position { file: f.name.clone(), line, col }
    }

    /// The source text of the token at `pos`.
    pub fn token_text(&self, pos: Pos) -> Option<std::borrow::Cow<'_, str>> {
        let (f, off) = self.find(pos)?;
        let mut s = scanner::Scanner::new(f.src.get(off as usize..)?, 0, scanner::Comments::Directives);
        s.next();
        Some(String::from_utf8_lossy(s.lit()))
    }

    /// The expression as in messages of the oracle (`syntax.String`).
    pub fn expr_string(&self, e: &ast::Expr) -> String {
        printer::expr_string(e, &|e| self.literal(e))
    }
    fn literal(&self, e: &ast::Expr) -> Option<String> {
        let (f, off) = self.find(e.pos)?;
        parser::literal_text(&f.src, off as usize, e)
    }
}

impl SourceFile {
    fn line_col(&self, off: u32) -> (usize, usize) {
        let line = self.line_starts.partition_point(|s| *s <= off);
        (line, (off - self.line_starts[line - 1]) as usize + 1)
    }
}
