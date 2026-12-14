//! Port of types2/errors.go. Error codes are not kept: nothing observes them.

use crate::types::*;
use dyigo_syntax::Pos;

/// An error under construction, possibly with several parts (`error_`).
#[derive(Default)]
pub struct ErrorDesc {
    pub desc: Vec<(Pos, String)>,
    pub soft: bool,
}

impl ErrorDesc {
    pub fn new() -> ErrorDesc {
        ErrorDesc::default()
    }
    pub fn addf(&mut self, pos: Pos, msg: impl Into<String>) {
        self.desc.push((pos, msg.into()));
    }
    pub fn is_empty(&self) -> bool {
        self.desc.is_empty()
    }
    pub fn pos(&self) -> Pos {
        self.desc.first().map_or(0, |d| d.0)
    }
}

impl Checker {
    pub fn add_alt_decl(&self, err: &mut ErrorDesc, o: ObjId) {
        let obj = self.obj(o);
        if obj.pos != 0 {
            err.addf(obj.pos, format!("other declaration of {}", obj.name));
        }
    }
    pub fn report(&mut self, err: ErrorDesc) {
        let first = err.desc.first().expect("no error");
        // Follow-on errors are only reported if nothing else was.
        // (As in the oracle, a phrase at the very start does not count.)
        let later = |s: &str| first.1.find(s).is_some_and(|i| i > 0);
        if self.had_error && (later("invalid operand") || later("invalid type")) {
            return;
        }
        // Constants with inherited initializers report at the constant.
        let pos = self.env.errpos.unwrap_or(first.0);
        let mut msg = first.1.clone();
        for (p, m) in &err.desc[1..] {
            msg.push_str("\n\t");
            if *p != 0 {
                msg.push_str(&format!("{}: ", self.source.borrow().position(*p)));
            }
            msg.push_str(m);
        }
        self.had_error = true;
        self.errors.push(CheckError { pos, msg: strip_annotations(&msg), soft: err.soft });
    }
    /// `check.error` and `check.errorf`: format the message at the call.
    pub fn error(&mut self, pos: Pos, msg: impl Into<String>) {
        let mut e = ErrorDesc::new();
        e.addf(pos, msg);
        self.report(e);
    }
    pub fn soft_error(&mut self, pos: Pos, msg: impl Into<String>) {
        let mut e = ErrorDesc::new();
        e.addf(pos, msg);
        e.soft = true;
        self.report(e);
    }
    pub fn version_error(&mut self, pos: Pos, v: GoVersion, msg: &str) {
        self.error(pos, format!("{msg} requires go{}.{} or later", v.0, v.1));
    }
}

/// Removes the subscripts of type parameters (₀ to ₉).
pub fn strip_annotations(s: &str) -> String {
    s.chars().filter(|c| !('₀'..='₉').contains(c)).collect()
}
