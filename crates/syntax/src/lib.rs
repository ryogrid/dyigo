//! Scanner, AST and parser. Oracle: reference/go/src/cmd/compile/internal/syntax.

pub mod ast;
pub mod parser;
pub mod scanner;

use std::fmt;

/// A byte offset into the concatenation of all files of a `SourceMap`.
pub type Pos = u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub pos: Pos,
    pub msg: String,
}

struct SourceFile {
    name: String,
    base: Pos,
    line_starts: Vec<u32>,
}

#[derive(Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
    next: Pos,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    pub file: String,
    pub line: usize,
    pub col: usize,
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.col)
    }
}

impl SourceMap {
    /// Registers a file and returns the position of its first byte.
    pub fn add(&mut self, name: &str, src: &[u8]) -> Pos {
        let base = self.next;
        let mut line_starts = vec![0];
        line_starts.extend(src.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i as u32 + 1));
        self.files.push(SourceFile { name: name.to_string(), base, line_starts });
        self.next = base.checked_add(src.len() as u32 + 1).expect("more than 4 GiB of source");
        base
    }

    pub fn position(&self, pos: Pos) -> Position {
        let i = self.files.partition_point(|f| f.base <= pos) - 1;
        let f = &self.files[i];
        let off = pos - f.base;
        let line = f.line_starts.partition_point(|s| *s <= off);
        Position { file: f.name.clone(), line, col: (off - f.line_starts[line - 1]) as usize + 1 }
    }
}
