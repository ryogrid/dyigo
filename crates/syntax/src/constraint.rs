//! Port of go/build/constraint: the expressions of `//go:build` lines.

use crate::unicode::{is_digit, is_letter};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Constraint {
    Tag(String),
    Not(Box<Constraint>),
    And(Box<Constraint>, Box<Constraint>),
    Or(Box<Constraint>, Box<Constraint>),
}

impl Constraint {
    pub fn eval(&self, ok: &dyn Fn(&str) -> bool) -> bool {
        match self {
            Constraint::Tag(t) => ok(t),
            Constraint::Not(x) => !x.eval(ok),
            Constraint::And(x, y) => x.eval(ok) & y.eval(ok),
            Constraint::Or(x, y) => x.eval(ok) | y.eval(ok),
        }
    }

    /// The minimum version implied by the expression, e.g. "go1.22", or "".
    pub fn go_version(&self) -> String {
        match self.min_version(true) {
            v if v < 0 => String::new(),
            0 => "go1".into(),
            v => format!("go1.{v}"),
        }
    }
    fn min_version(&self, positive: bool) -> i64 {
        match self {
            Constraint::And(x, y) | Constraint::Or(x, y) => {
                let (a, b) = (x.min_version(positive), y.min_version(positive));
                if matches!(self, Constraint::And(..)) == positive { a.max(b) } else { a.min(b) }
            }
            Constraint::Not(x) => x.min_version(!positive),
            Constraint::Tag(_) if !positive => -1,
            Constraint::Tag(t) if t == "go1" => 0,
            Constraint::Tag(t) => t.split_once("go1.").and_then(|(_, v)| v.parse().ok()).unwrap_or(-1),
        }
    }
}

/// The part of a comment line after `marker`, which must be a word of its own.
fn after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let rest = line.trim().strip_prefix(marker)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// Is this line a `//go:build` line? The expression may be malformed.
pub fn is_go_build(line: &str) -> bool {
    line.starts_with("//go:build") && after(line, "//go:build").is_some()
}

/// Is this line a `// +build` line?
pub fn is_plus_build(line: &str) -> bool {
    line.strip_prefix("//").is_some_and(|l| after(l, "+build").is_some())
}

/// Parses a `//go:build` or `// +build` line. `None` if it is neither or malformed.
pub fn parse(line: &str) -> Option<Constraint> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    if line.contains('\n') || !line.starts_with("//") {
        return None;
    }
    if is_go_build(line) {
        let mut p = Parser { s: after(line, "//go:build")?, tok: "", size: 0 };
        let x = p.or()?;
        return p.tok.is_empty().then_some(x);
    }
    let text = after(&line[2..], "+build")?;
    // Spaces separate alternatives, commas terms that must all hold.
    let mut alternatives = text.split_whitespace().map(|clause| {
        let terms = clause.split(',').map(|lit| {
            let (neg, name) = lit.strip_prefix('!').map_or((false, lit), |n| (true, n));
            // A malformed name stands for the tag "ignore".
            let valid = !name.is_empty() && name.chars().all(is_tag_char);
            let tag = Constraint::Tag(if valid { name.into() } else { "ignore".into() });
            let neg = neg && lit != "!" && !lit.starts_with("!!");
            if neg { Constraint::Not(Box::new(tag)) } else { tag }
        });
        terms.reduce(|x, y| Constraint::And(Box::new(x), Box::new(y))).expect("split yields an element")
    });
    let first = alternatives.next().unwrap_or(Constraint::Tag("ignore".into()));
    Some(alternatives.fold(first, |x, y| Constraint::Or(Box::new(x), Box::new(y))))
}

fn is_tag_char(c: char) -> bool {
    is_letter(c) || is_digit(c) || c == '_' || c == '.'
}

struct Parser<'a> {
    s: &'a str,
    /// The last token; empty at the end.
    tok: &'a str,
    size: usize,
}

impl Parser<'_> {
    fn or(&mut self) -> Option<Constraint> {
        let mut x = self.and()?;
        while self.tok == "||" {
            x = Constraint::Or(Box::new(x), Box::new(self.and()?));
        }
        Some(x)
    }
    fn and(&mut self) -> Option<Constraint> {
        let mut x = self.not()?;
        while self.tok == "&&" {
            x = Constraint::And(Box::new(x), Box::new(self.not()?));
        }
        Some(x)
    }
    fn not(&mut self) -> Option<Constraint> {
        self.size += 1;
        if self.size > 1000 {
            return None;
        }
        self.lex()?;
        if self.tok == "!" {
            self.lex()?;
            // atom rejects a second "!".
            return Some(Constraint::Not(Box::new(self.atom()?)));
        }
        self.atom()
    }
    fn atom(&mut self) -> Option<Constraint> {
        if self.tok == "(" {
            let x = self.or()?;
            if self.tok != ")" {
                return None;
            }
            self.lex()?;
            return Some(x);
        }
        if !self.tok.starts_with(is_tag_char) {
            return None;
        }
        let x = Constraint::Tag(self.tok.into());
        self.lex()?;
        Some(x)
    }
    fn lex(&mut self) -> Option<()> {
        self.s = self.s.trim_start_matches([' ', '\t']);
        let n = match self.s.bytes().next() {
            None => 0,
            Some(b'(' | b')' | b'!') => 1,
            Some(b'&') if self.s.starts_with("&&") => 2,
            Some(b'|') if self.s.starts_with("||") => 2,
            _ => {
                let n = self.s.find(|c| !is_tag_char(c)).unwrap_or(self.s.len());
                if n == 0 {
                    return None;
                }
                n
            }
        };
        (self.tok, self.s) = self.s.split_at(n);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    fn eval(s: &str) -> Option<bool> {
        parse(s).map(|c| c.eval(&|t| matches!(t, "linux" | "amd64" | "go1.22")))
    }
    #[test]
    fn expressions() {
        assert_eq!(eval("//go:build linux && !windows"), Some(true));
        assert_eq!(eval("//go:build (arm64 || amd64) && cgo"), Some(false));
        assert_eq!(eval("//go:build linux && (arm64 || !amd64)"), Some(false));
        assert_eq!(eval("//go:build !!linux"), None);
        assert_eq!(eval("//go:build linux &&"), None);
        assert_eq!(eval("//go:build (linux"), None);
        assert_eq!(eval("//go:build"), None);
        assert_eq!(eval("//go:buildlinux"), None);
        assert_eq!(eval("// +build windows linux,amd64"), Some(true));
        assert_eq!(eval("//+build !linux"), Some(false));
    }
    #[test]
    fn versions() {
        let v = |s: &str| parse(&format!("//go:build {s}")).unwrap().go_version();
        assert_eq!(v("linux && go1.22"), "go1.22");
        assert_eq!(v("(linux && go1.22) || (windows && go1.20)"), "go1.20");
        assert_eq!(v("linux || (windows && go1.22)"), "");
        assert_eq!(v("!go1.22"), "");
        assert_eq!(v("go1"), "go1");
    }
}
