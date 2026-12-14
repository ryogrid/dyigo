//! Port of types2/version.go.

use crate::types::*;
use dyigo_syntax::Pos;

pub const GO1_9: GoVersion = GoVersion(1, 9);
pub const GO1_13: GoVersion = GoVersion(1, 13);
pub const GO1_14: GoVersion = GoVersion(1, 14);
pub const GO1_17: GoVersion = GoVersion(1, 17);
pub const GO1_18: GoVersion = GoVersion(1, 18);
pub const GO1_20: GoVersion = GoVersion(1, 20);
pub const GO1_21: GoVersion = GoVersion(1, 21);
pub const GO1_22: GoVersion = GoVersion(1, 22);
pub const GO1_23: GoVersion = GoVersion(1, 23);
pub const GO1_26: GoVersion = GoVersion(1, 26);
pub const GO1_27: GoVersion = GoVersion(1, 27);
pub const GO_CURRENT: GoVersion = GO1_27;

/// Parses "go1.N", ignoring patch releases and suffixes. Invalid input gives
/// the invalid version.
pub fn as_go_version(v: &str) -> GoVersion {
    let Some(r) = v.strip_prefix("go") else { return GoVersion::default() };
    let mut parts = r.split('.');
    let num = |s: Option<&str>| -> Option<u32> {
        let s = s?;
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        s[..end].parse().ok()
    };
    match (num(parts.next()), parts.next()) {
        (Some(major), None) => GoVersion(major, 0),
        (Some(major), minor) => num(minor).map_or(GoVersion::default(), |m| GoVersion(major, m)),
        _ => GoVersion::default(),
    }
}

impl GoVersion {
    pub fn is_valid(self) -> bool {
        self != GoVersion::default()
    }
}

impl Checker {
    pub fn allow_version(&self, want: GoVersion) -> bool {
        !self.env.version.is_valid() || self.env.version >= want
    }
    /// Reports "`what` requires goX.Y or later" unless the version permits it.
    pub fn verify_version(&mut self, pos: Pos, v: GoVersion, what: &str) -> bool {
        if !self.allow_version(v) {
            self.version_error(pos, v, what);
            return false;
        }
        true
    }
}
