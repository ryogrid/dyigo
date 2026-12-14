//! A small regular expression matcher for the syntax of package regexp that the
//! official test suites and cmd/go use. It only answers whether there is a match, by simulating an
//! NFA, so it runs in linear time like the original.

type Class = Vec<(char, char)>;

enum Node {
    Char(char),
    /// Ranges, negated or not.
    Class(Class, bool),
    /// Any character but newline.
    Any,
    Begin,
    End,
    /// `\b`, or `\B` if false.
    Boundary(bool),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat(Box<Node>, u32, Option<u32>),
}

enum Inst {
    Char(char),
    Class(Class, bool),
    Any,
    Begin,
    End,
    Boundary(bool),
    Split(usize, usize),
    Jump(usize),
    Match,
}

pub struct Regex {
    prog: Vec<Inst>,
}

impl Regex {
    pub fn new(pattern: &str) -> Result<Regex, String> {
        let mut p = Parser { s: pattern.chars().collect(), i: 0, fold: false };
        let n = p.alt()?;
        if p.i < p.s.len() {
            return Err(format!("unexpected ) in {pattern:?}"));
        }
        let mut prog = vec![];
        emit(&n, &mut prog);
        prog.push(Inst::Match);
        Ok(Regex { prog })
    }

    pub fn is_match(&self, text: &str) -> bool {
        let text: Vec<char> = text.chars().collect();
        let (mut cur, mut next) = (vec![], vec![]);
        // The step at which each instruction was added last.
        let mut seen = vec![usize::MAX; self.prog.len()];
        for i in 0..=text.len() {
            // A match may start anywhere.
            if self.add(0, i, &text, &mut seen, &mut cur) {
                return true;
            }
            let Some(&c) = text.get(i) else { break };
            for pc in cur.drain(..) {
                let ok = match &self.prog[pc] {
                    Inst::Char(d) => c == *d,
                    Inst::Any => c != '\n',
                    Inst::Class(r, negated) => r.iter().any(|(a, b)| (*a..=*b).contains(&c)) != *negated,
                    _ => false,
                };
                if ok && self.add(pc + 1, i + 1, &text, &mut seen, &mut next) {
                    return true;
                }
            }
            std::mem::swap(&mut cur, &mut next);
        }
        false
    }

    /// Adds the states reachable from `pc` without consuming a character; true if the
    /// match is complete.
    fn add(&self, pc: usize, i: usize, text: &[char], seen: &mut [usize], out: &mut Vec<usize>) -> bool {
        let word = |i: Option<usize>| i.and_then(|i| text.get(i)).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_');
        let mut stack = vec![pc];
        while let Some(pc) = stack.pop() {
            if std::mem::replace(&mut seen[pc], i) == i {
                continue;
            }
            let pass = match &self.prog[pc] {
                Inst::Match => return true,
                Inst::Jump(t) => {
                    stack.push(*t);
                    continue;
                }
                Inst::Split(a, b) => {
                    stack.extend([*a, *b]);
                    continue;
                }
                Inst::Begin => i == 0,
                Inst::End => i == text.len(),
                Inst::Boundary(want) => (word(i.checked_sub(1)) != word(Some(i))) == *want,
                _ => {
                    out.push(pc);
                    continue;
                }
            };
            if pass {
                stack.push(pc + 1);
            }
        }
        false
    }
}

fn emit(n: &Node, prog: &mut Vec<Inst>) {
    match n {
        Node::Char(c) => prog.push(Inst::Char(*c)),
        Node::Class(r, neg) => prog.push(Inst::Class(r.clone(), *neg)),
        Node::Any => prog.push(Inst::Any),
        Node::Begin => prog.push(Inst::Begin),
        Node::End => prog.push(Inst::End),
        Node::Boundary(b) => prog.push(Inst::Boundary(*b)),
        Node::Cat(v) => v.iter().for_each(|n| emit(n, prog)),
        Node::Alt(v) => {
            let mut exits = vec![];
            for (i, n) in v.iter().enumerate() {
                if i + 1 == v.len() {
                    emit(n, prog);
                    break;
                }
                let split = prog.len();
                prog.push(Inst::Jump(0));
                emit(n, prog);
                exits.push(prog.len());
                prog.push(Inst::Jump(0));
                prog[split] = Inst::Split(split + 1, prog.len());
            }
            let end = prog.len();
            exits.into_iter().for_each(|e| prog[e] = Inst::Jump(end));
        }
        Node::Repeat(n, min, max) => {
            (0..*min).for_each(|_| emit(n, prog));
            let Some(max) = max else {
                let split = prog.len();
                prog.push(Inst::Jump(0));
                emit(n, prog);
                prog.push(Inst::Jump(split));
                prog[split] = Inst::Split(split + 1, prog.len());
                return;
            };
            let mut splits = vec![];
            for _ in *min..*max {
                splits.push(prog.len());
                prog.push(Inst::Jump(0));
                emit(n, prog);
            }
            let end = prog.len();
            splits.into_iter().for_each(|s| prog[s] = Inst::Split(s + 1, end));
        }
    }
}

struct Parser {
    s: Vec<char>,
    i: usize,
    /// `(?i)` is in effect.
    fold: bool,
}

const DIGIT: &[(char, char)] = &[('0', '9')];
const WORD: &[(char, char)] = &[('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')];
const SPACE: &[(char, char)] = &[('\t', '\n'), ('\x0c', '\r'), (' ', ' ')];

fn complement(r: &[(char, char)]) -> Class {
    let (mut out, mut lo) = (vec![], '\0');
    for (a, b) in r {
        if lo < *a {
            out.push((lo, char::from_u32(*a as u32 - 1).unwrap()));
        }
        lo = char::from_u32(*b as u32 + 1).unwrap();
    }
    out.push((lo, char::MAX));
    out
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn got(&mut self, t: &str) -> bool {
        let g = t.chars().enumerate().all(|(k, c)| self.s.get(self.i + k) == Some(&c));
        if g {
            self.i += t.chars().count();
        }
        g
    }

    fn alt(&mut self) -> Result<Node, String> {
        let mut v = vec![self.cat()?];
        while self.got("|") {
            v.push(self.cat()?);
        }
        Ok(if v.len() == 1 { v.remove(0) } else { Node::Alt(v) })
    }

    fn cat(&mut self) -> Result<Node, String> {
        let mut v = vec![];
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let mut n = self.atom()?;
            while let Some(c) = self.peek() {
                let (min, max) = match c {
                    '*' => (0, None),
                    '+' => (1, None),
                    '?' => (0, Some(1)),
                    '{' => match self.bounds() {
                        Some(b) => b,
                        None => break, // A literal brace.
                    },
                    _ => break,
                };
                self.i += 1;
                // Laziness does not change whether there is a match.
                self.got("?");
                if min > 1000 || max.is_some_and(|m| m > 1000 || m < min) {
                    return Err("invalid repeat count".into());
                }
                n = Node::Repeat(Box::new(n), min, max);
            }
            v.push(n);
        }
        Ok(Node::Cat(v))
    }

    /// `{n}`, `{n,}` or `{n,m}`; leaves the cursor at the closing brace.
    fn bounds(&mut self) -> Option<(u32, Option<u32>)> {
        let end = self.i + self.s[self.i..].iter().position(|c| *c == '}')?;
        let text: String = self.s[self.i + 1..end].iter().collect();
        let r = match text.split_once(',') {
            None => {
                let n = text.parse().ok()?;
                (n, Some(n))
            }
            Some((n, "")) => (n.parse().ok()?, None),
            Some((n, m)) => (n.parse().ok()?, Some(m.parse().ok()?)),
        };
        self.i = end;
        Some(r)
    }

    fn literal(&self, c: char) -> Node {
        if self.fold && c.is_ascii_alphabetic() {
            let (l, u) = (c.to_ascii_lowercase(), c.to_ascii_uppercase());
            return Node::Class(vec![(l, l), (u, u)], false);
        }
        Node::Char(c)
    }

    fn atom(&mut self) -> Result<Node, String> {
        let c = self.s[self.i];
        self.i += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Begin,
            '$' => Node::End,
            '*' | '+' | '?' => return Err(format!("missing argument to repetition operator {c}")),
            '(' => {
                let fold = self.fold;
                if self.got("?i)") {
                    self.fold = true;
                    return Ok(Node::Cat(vec![]));
                }
                if self.got("?i:") {
                    self.fold = true;
                } else if !self.got("?:") && self.peek() == Some('?') {
                    return Err("unsupported group".into());
                }
                let n = self.alt()?;
                if !self.got(")") {
                    return Err("missing closing )".into());
                }
                self.fold = fold;
                n
            }
            '[' => {
                let negated = self.got("^");
                let mut r = vec![];
                let mut first = true;
                while first || self.peek() != Some(']') {
                    first = false;
                    self.class_item(&mut r)?;
                }
                self.i += 1;
                Node::Class(r, negated)
            }
            '\\' => match self.peek() {
                Some('b') => {
                    self.i += 1;
                    Node::Boundary(true)
                }
                Some('B') => {
                    self.i += 1;
                    Node::Boundary(false)
                }
                _ => match self.escape()? {
                    Ok(c) => self.literal(c),
                    Err(class) => Node::Class(class, false),
                },
            },
            c => self.literal(c),
        })
    }

    fn class_item(&mut self, out: &mut Class) -> Result<(), String> {
        const NAMED: &[(&str, &[(char, char)])] = &[
            ("[:alnum:]", &[('0', '9'), ('A', 'Z'), ('a', 'z')]), ("[:alpha:]", &[('A', 'Z'), ('a', 'z')]),
            ("[:digit:]", DIGIT), ("[:lower:]", &[('a', 'z')]), ("[:upper:]", &[('A', 'Z')]), ("[:space:]", &[('\t', '\r'), (' ', ' ')]),
        ];
        for (name, r) in NAMED {
            if self.got(name) {
                out.extend_from_slice(r);
                return Ok(());
            }
        }
        let Some(lo) = self.class_char(out)? else { return Ok(()) };
        let mut hi = lo;
        if self.peek() == Some('-') && self.s.get(self.i + 1).is_some_and(|c| *c != ']') {
            self.i += 1;
            hi = self.class_char(out)?.ok_or("invalid class range")?;
            if hi < lo {
                return Err("invalid class range".into());
            }
        }
        out.push((lo, hi));
        Ok(())
    }
    /// One character, or `None` after adding a class like `\d`.
    fn class_char(&mut self, out: &mut Class) -> Result<Option<char>, String> {
        let c = self.peek().ok_or("missing closing ]")?;
        self.i += 1;
        if c != '\\' {
            return Ok(Some(c));
        }
        Ok(match self.escape()? {
            Ok(c) => Some(c),
            Err(r) => {
                out.extend(r);
                None
            }
        })
    }

    /// After a backslash: a character (`Ok`) or a class (`Err`).
    fn escape(&mut self) -> Result<Result<char, Class>, String> {
        let c = self.peek().ok_or("trailing backslash")?;
        self.i += 1;
        Ok(match c {
            'd' => Err(DIGIT.to_vec()),
            'w' => Err(WORD.to_vec()),
            's' => Err(SPACE.to_vec()),
            'D' => Err(complement(DIGIT)),
            'W' => Err(complement(WORD)),
            'S' => Err(complement(SPACE)),
            'n' => Ok('\n'),
            't' => Ok('\t'),
            'r' => Ok('\r'),
            'x' => {
                let hex: String = self.s.iter().skip(self.i).take(2).collect();
                self.i += 2;
                Ok(u8::from_str_radix(&hex, 16).map_err(|_| "invalid escape")?.into())
            }
            c if c.is_ascii_alphanumeric() => return Err(format!("unsupported escape \\{c}")),
            c => Ok(c),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Regex;

    #[test]
    fn matches() {
        let m = |p: &str, t: &str| Regex::new(p).unwrap().is_match(t);
        assert!(m("a.c|x+y", "__xxxy"));
        assert!(!m("^a.c$", "abcd"));
        assert!(m(r"cannot use .* \(.*\) as \[\]int", "cannot use x (type T) as []int value"));
        assert!(m(r"\bfoo\b", "a foo b") && !m(r"\bfoo\b", "afoob"));
        assert!(m("[^a-c]{2,3}$", "abxy") && !m("^[^a-c]{2,3}$", "abxy"));
        assert!(m("x{", "x{") && m("a{0}b", "b"));
        assert!(m("(foo|bar)?baz", "barbaz"));
        assert!(m(r"[\w.]+:\d+", "x.go:12") && m("[]a]", "]") && m("[a-]", "-"));
        assert!(!m("a.b", "a\nb"));
        assert!(m("(?i)ABC", "xabc"));
        assert!(m("", "") && m("(|a)*b", "aab"));
        assert!(Regex::new("(a").is_err() && Regex::new("*a").is_err() && Regex::new("a)").is_err());
    }
}
