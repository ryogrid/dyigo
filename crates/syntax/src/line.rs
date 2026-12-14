//! Line directives: `//line file:line[:col]` and `/*line file:line[:col]*/`.

use crate::scanner::{Comments, Event, Scanner, Tok};

/// From `off` on, positions are relative to file:line:col.
pub struct LineBase {
    pub off: u32,
    pub file: String,
    pub line: usize,
    /// 0 if unknown.
    pub col: usize,
}

const POS_MAX: u64 = 1 << 30;

struct Directive {
    file: String,
    line: usize,
    col: usize,
    has_col: bool,
}

/// Parses the comment at `start` if it is a line directive. `Err` has the offset
/// and text of a message (`updateBase`).
fn parse(src: &[u8], start: usize, len: usize) -> Option<Result<Directive, (usize, String)>> {
    let c = &src[start..start + len];
    let text = if c.starts_with(b"/*") {
        &c[2..len - 2]
    } else {
        if start > 0 && src[start - 1] != b'\n' {
            return None;
        }
        c[2..].strip_suffix(b"\r").unwrap_or(&c[2..])
    };
    let text = String::from_utf8_lossy(text.strip_prefix(b"line ")?).into_owned();
    // The offset after the last colon of t, and the number there.
    let trailing = |t: &str| -> Option<(usize, Option<u64>)> {
        let i = t.rfind(':')? + 1;
        let digits = !t[i..].is_empty() && t[i..].bytes().all(|b| b.is_ascii_digit());
        Some((i, if digits { t[i..].parse().ok() } else { None }))
    };
    let invalid = |what: &str, i: usize| Some(Err((start + 7 + i, format!("invalid {what} number: {}", &text[i..]))));
    let valid = |n: u64| n > 0 && n <= POS_MAX;

    let (mut i, n) = trailing(&text)?;
    let Some(n) = n else { return invalid("line", i) };
    let (mut line, mut col, mut rest) = (n, 0, &text[..]);
    let has_col = if let Some((i2, Some(n2))) = trailing(&text[..i - 1]) {
        (line, col) = (n2, n);
        if !valid(col) {
            return invalid("column", i);
        }
        rest = &text[..i - 1];
        i = i2;
        true
    } else {
        false
    };
    if !valid(line) {
        return Some(Err((start + 7 + i, format!("invalid line number: {}", &rest[i..]))));
    }
    Some(Ok(Directive { file: text[..i - 1].into(), line: line as usize, col: col as usize, has_col }))
}

/// The message about a malformed line directive, with its offset.
pub fn check(src: &[u8], start: usize, len: usize) -> Option<(usize, String)> {
    parse(src, start, len)?.err()
}

pub fn line_bases(name: &str, src: &[u8]) -> Vec<LineBase> {
    let mut out: Vec<LineBase> = vec![];
    // Scanning is only necessary for the few files with such comments.
    if !src.windows(7).any(|w| w == b"//line " || w == b"/*line ") {
        return out;
    }
    let mut s = Scanner::new(src, 0, Comments::Directives);
    loop {
        s.next();
        for e in s.events.drain(..) {
            let Event::Comment { start, len, .. } = e else { continue };
            let Some(Ok(d)) = parse(src, start, len) else { continue };
            let file = match &d.file[..] {
                // With a column, an empty name is the previous one.
                "" if d.has_col => out.last().map_or(name, |b| &b.file).to_string(),
                "" => String::new(),
                f if f.starts_with('/') => clean(f),
                f => match name.rfind('/') {
                    Some(0) => clean(&format!("/{f}")),
                    Some(i) => clean(&format!("{}/{f}", &name[..i])),
                    None => clean(f),
                },
            };
            // The newline belongs to a line comment.
            let off = start + len + (src[start + 1] == b'/') as usize;
            out.push(LineBase { off: off as u32, file, line: d.line, col: d.col });
        }
        if s.tok == Tok::Eof {
            return out;
        }
    }
}

/// filepath.Clean.
pub fn clean(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut out: Vec<&str> = vec![];
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." if out.last().is_some_and(|l| *l != "..") => {
                out.pop();
            }
            ".." if rooted => {}
            p => out.push(p),
        }
    }
    let s = out.join("/");
    match (rooted, s.is_empty()) {
        (true, _) => format!("/{s}"),
        (false, true) => ".".into(),
        _ => s,
    }
}
