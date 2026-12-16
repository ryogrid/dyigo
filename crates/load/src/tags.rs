//! Which files belong to the build: build tags, file name suffixes and
//! `//go:build` lines. Oracle: go/build/build.go, internal/buildcfg/exp.go.

use dyigo_syntax::constraint::{self, Constraint};
use std::collections::BTreeSet;

/// The current release; `go1.1` to `go1.27` are satisfied.
pub const RELEASE: u32 = 27;

/// Experiments enabled by default on linux/amd64 (the baseline in exp.go).
const BASELINE: [&str; 7] = [
    "regabiwrappers", "regabiargs", "dwarf5", "jsonv2", "greenteagc", "randomizedheapbase64", "sizespecializedmalloc",
];

const KNOWN_OS: [&str; 18] = [
    "aix", "android", "darwin", "dragonfly", "freebsd", "hurd", "illumos", "ios", "js", "linux", "nacl", "netbsd",
    "openbsd", "plan9", "solaris", "wasip1", "windows", "zos",
];
const KNOWN_ARCH: [&str; 24] = [
    "386", "amd64", "amd64p32", "arm", "armbe", "arm64", "arm64be", "loong64", "mips", "mipsle", "mips64", "mips64le",
    "mips64p32", "mips64p32le", "ppc", "ppc64", "ppc64le", "riscv", "riscv64", "s390", "s390x", "sparc", "sparc64", "wasm",
];

#[derive(Clone, Debug)]
pub struct Tags(BTreeSet<String>);

impl Default for Tags {
    /// linux/amd64 without cgo. Packages that contain assembly, above all crypto/..., have
    /// another implementation for the tag purego; many others outside the standard library (klauspost/compress, snappy, ...)
    /// for the tag noasm, which gc does not set but which means what dyigo needs.
    fn default() -> Tags {
        let mut t: BTreeSet<String> = ["linux", "amd64", "gc", "unix", "amd64.v1", "purego", "noasm"].map(String::from).into();
        t.extend((1..=RELEASE).map(|i| format!("go1.{i}")));
        t.extend(BASELINE.map(|e| format!("goexperiment.{e}")));
        Tags(t)
    }
}

impl Tags {
    /// Turns a tag on or off, e.g. "cgo" or "purego".
    pub fn set(&mut self, tag: &str, on: bool) {
        if on {
            self.0.insert(tag.into());
        } else {
            self.0.remove(tag);
        }
    }

    /// Applies a GOEXPERIMENT string such as "arenas,nojsonv2".
    pub fn set_experiments(&mut self, list: &str) {
        for f in list.split(',').filter(|f| !f.is_empty()) {
            if f == "none" {
                // The register ABI cannot be turned off on amd64.
                self.0.retain(|t| !t.starts_with("goexperiment.") || t.starts_with("goexperiment.regabi"));
                continue;
            }
            let (name, on) = f.strip_prefix("no").map_or((f, true), |n| (n, false));
            if !name.starts_with("regabi") {
                self.set(&format!("goexperiment.{name}"), on);
            }
        }
    }

    pub fn contains(&self, tag: &str) -> bool {
        self.0.contains(if tag == "boringcrypto" { "goexperiment.boringcrypto" } else { tag })
    }

    pub fn eval(&self, c: &Constraint) -> bool {
        c.eval(&|t| self.contains(t))
    }

    /// Does the name, such as `x_linux_amd64.go`, permit the file?
    pub fn match_name(&self, name: &str) -> bool {
        let stem = name.split('.').next().unwrap_or("");
        // A file named just linux.go is not constrained.
        let Some((_, rest)) = stem.split_once('_') else { return true };
        let mut parts: Vec<&str> = rest.split('_').collect();
        if parts.last() == Some(&"test") {
            parts.pop();
        }
        match parts[..] {
            [.., os, arch] if KNOWN_OS.contains(&os) && KNOWN_ARCH.contains(&arch) => self.contains(os) && self.contains(arch),
            [.., x] if KNOWN_OS.contains(&x) || KNOWN_ARCH.contains(&x) => self.contains(x),
            _ => true,
        }
    }

    /// Do the constraints in the file header permit the file?
    pub fn match_header(&self, src: &[u8]) -> Result<bool, String> {
        let (plus, go_build) = header(src)?;
        if let Some(l) = go_build {
            let c = constraint::parse(l).ok_or_else(|| format!("parsing //go:build line: {l}"))?;
            return Ok(self.eval(&c));
        }
        Ok(plus.into_iter().filter(|l| constraint::is_plus_build(l)).all(|l| constraint::parse(l).is_none_or(|c| self.eval(&c))))
    }
}

/// The `//` lines that can be `+build` lines, which a blank line must follow, and
/// the `//go:build` line before the first line of code (`parseFileHeader`).
fn header(src: &[u8]) -> Result<(Vec<&str>, Option<&str>), String> {
    let (mut comments, mut accepted) = (vec![], 0);
    let mut go_build = None;
    let mut ended = false;
    let mut in_comment = false;
    'lines: for line in src.split(|b| *b == b'\n') {
        let mut line = line.trim_ascii();
        if line.is_empty() && !ended {
            accepted = comments.len();
            continue;
        }
        if line.starts_with(b"//") {
            if let Ok(l) = std::str::from_utf8(line) {
                if !in_comment && constraint::is_go_build(l) && go_build.replace(l).is_some() {
                    return Err("multiple //go:build comments".into());
                }
                if !ended {
                    comments.push(l);
                }
            }
        } else {
            ended = true;
        }
        while !line.is_empty() {
            if in_comment {
                let Some(i) = line.windows(2).position(|w| w == b"*/") else { continue 'lines };
                in_comment = false;
                line = line[i + 2..].trim_ascii();
            } else if line.starts_with(b"//") {
                continue 'lines;
            } else if line.starts_with(b"/*") {
                in_comment = true;
                line = &line[2..];
            } else {
                break 'lines;
            }
        }
    }
    comments.truncate(accepted);
    Ok((comments, go_build))
}

#[cfg(test)]
mod tests {
    use super::Tags;

    #[test]
    fn names() {
        let t = Tags::default();
        for n in ["x.go", "linux.go", "windows.go", "x_linux.go", "x_linux_amd64.go", "x_amd64.go", "a_foo.go", "x_linux_test.go", "x_unix.go"] {
            assert!(t.match_name(n), "{n}");
        }
        for n in ["x_windows.go", "x_linux_arm64.go", "x_386.go", "x_windows_amd64.go", "_windows.s", "x_plan9_test.go"] {
            assert!(!t.match_name(n), "{n}");
        }
    }

    #[test]
    fn headers() {
        let mut t = Tags::default();
        let m = |t: &Tags, s: &str| t.match_header(s.as_bytes());
        assert_eq!(m(&t, "// Copyright\n\n//go:build unix && !cgo\n\npackage p\n"), Ok(true));
        assert_eq!(m(&t, "//go:build ignore\npackage p\n"), Ok(false));
        assert_eq!(m(&t, "package p\n//go:build ignore\n"), Ok(true));
        assert_eq!(m(&t, "/* c\n//go:build ignore\n*/\npackage p\n"), Ok(true));
        assert_eq!(m(&t, "// +build ignore\n\npackage p\n"), Ok(false));
        assert_eq!(m(&t, "// +build ignore\npackage p\n"), Ok(true));
        assert_eq!(m(&t, "//go:build go1.27 && goexperiment.jsonv2\n"), Ok(true));
        assert!(m(&t, "//go:build linux\n//go:build amd64\n").is_err() && m(&t, "//go:build (\n").is_err());
        t.set("purego", true);
        t.set_experiments("arenas,nojsonv2");
        assert_eq!(m(&t, "//go:build purego && goexperiment.arenas && !goexperiment.jsonv2\n"), Ok(true));
    }
}
