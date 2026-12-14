//! Port of the handling of `//go:` comments in noder/noder.go and noder/lex.go, for
//! packages outside the standard library on amd64.

use dyigo_syntax::ast::{File, Pragma};
use dyigo_syntax::scanner::{unquote, Comments, LitKind, Scanner, Tok};
use dyigo_syntax::{Error, Pos, SourceMap};
use dyigo_types2::typestring::quote;

/// ir.PragmaFlag; a bit for each directive that only certain declarations may have.
pub type Flags = u32;
pub const NOESCAPE: Flags = 1;
pub const NOSPLIT: Flags = 1 << 1;
pub const SYSTEMSTACK: Flags = 1 << 2;
pub const UINTPTR_KEEP_ALIVE: Flags = 1 << 3;
pub const UINTPTR_ESCAPES: Flags = 1 << 4;
pub const GO_BUILD: Flags = 1 << 5;
const NOWRITEBARRIER: Flags = 1 << 6;
/// Other directives for functions, which need no distinction.
const OTHER: Flags = 1 << 7;
pub const FUNC: Flags = !GO_BUILD;

fn flag(verb: &str) -> Flags {
    match verb {
        "go:build" => GO_BUILD,
        "go:noescape" => NOESCAPE,
        "go:nosplit" => NOSPLIT,
        "go:systemstack" => SYSTEMSTACK,
        "go:nowritebarrier" | "go:nowritebarrierrec" | "go:yeswritebarrierrec" => NOWRITEBARRIER,
        "go:uintptrkeepalive" => UINTPTR_KEEP_ALIVE,
        "go:uintptrescapes" => UINTPTR_ESCAPES | UINTPTR_KEEP_ALIVE,
        "go:norace" | "go:noinline" | "go:nocheckptr" | "go:cgo_unsafe_args" | "go:registerparams" => OTHER,
        _ => 0,
    }
}

/// What remains of a directive for the checks of the declaration it belongs to.
pub enum Directive {
    Flag(Flags),
    Embed,
    Linkname { verb: &'static str, local: String, remote: Option<String> },
    Nothing,
}

/// Reports errors in all directives of a file, and those that belong to no declaration.
pub fn directives(f: &File, map: &SourceMap) -> Vec<Error> {
    let mut errors = vec![];
    for p in &f.pragmas {
        // Only files made by cgo may contain its directives.
        let cgo = || map.absolute_position(p.pos).file.rsplit('/').next().is_some_and(|f| f.starts_with("_cgo_"));
        let mut err = |msg: String| errors.push(Error { pos: p.pos, msg });
        let d = parse(p, &cgo, &mut err);
        if p.owner.is_none() {
            match d {
                Directive::Flag(f) if f != 0 => err("misplaced compiler directive".into()),
                Directive::Embed => err("misplaced go:embed directive".into()),
                _ => {}
            }
        }
    }
    errors
}

/// The directives of a file, whose errors have been reported by `directives`.
pub fn parsed(f: &File) -> impl Iterator<Item = (Pos, Option<Pos>, Directive)> + '_ {
    f.pragmas.iter().map(|p| (p.pos, p.owner, parse(p, &|| true, &mut |_| {})))
}

fn parse(p: &Pragma, cgo_file: &dyn Fn() -> bool, err: &mut dyn FnMut(String)) -> Directive {
    let text = &p.text[..];
    if !p.blank {
        // A directive must be on a line by itself.
        err("misplaced compiler directive".into());
        return Directive::Nothing;
    }
    let verb = text.split(' ').next().unwrap_or("");
    let has_args = text.len() > verb.len();
    let fields: Vec<&str> = text.split_whitespace().collect();
    match verb {
        "go:wasmimport" if has_args => {
            if fields.len() != 3 {
                err("usage: //go:wasmimport importmodule importname".into());
            }
            return Directive::Nothing; // only used for wasm
        }
        "go:wasmexport" if has_args => {
            if fields.len() != 2 {
                err("usage: //go:wasmexport exportname".into());
            }
            return Directive::Nothing;
        }
        "go:linkname" | "go:linknamestd" if has_args => {
            if !(2..=3).contains(&fields.len()) {
                err(format!("usage: //{verb} localname [linkname]"));
                return Directive::Nothing;
            }
            let verb = if verb == "go:linkname" { "go:linkname" } else { "go:linknamestd" };
            return Directive::Linkname { verb, local: fields[1].into(), remote: fields.get(2).map(|s| s.to_string()) };
        }
        "go:embed" => {
            let n = match embed_patterns(&text[verb.len()..]) {
                Ok(v) => v.len(),
                Err(msg) => {
                    err(msg);
                    0
                }
            };
            if n == 0 {
                err("usage: //go:embed pattern...".into());
                return Directive::Nothing;
            }
            return Directive::Embed;
        }
        _ => {}
    }
    if verb == "go:cgo_import_dynamic" && has_args {
        // Permitted everywhere, since golang.org/x/sys/unix and others need it.
        let fields = cgo_fields(text);
        if let Some(lib) = fields.get(3) {
            let lib = lib.trim_matches('"');
            if !lib.is_empty() && !safe_arg(lib) && !cgo_file() {
                err(format!("invalid library name {} in cgo_import_dynamic directive", quote(lib)));
            }
            cgo_directive(text, err);
            return Directive::Nothing;
        }
    }
    if verb.starts_with("go:cgo_") {
        if !cgo_file() {
            err(format!("//{text} only allowed in cgo-generated code"));
        }
        cgo_directive(text, err);
    }
    let flag = flag(verb);
    if flag & (SYSTEMSTACK | NOWRITEBARRIER) != 0 {
        err(format!("//{verb} only allowed in runtime"));
    }
    if flag == UINTPTR_KEEP_ALIVE {
        err(format!("//{verb} is only allowed in the standard library"));
    }
    Directive::Flag(flag)
}

/// The value of a Go string literal.
fn unquoted(s: &str) -> Option<String> {
    let mut sc = Scanner::new(s.as_bytes(), 0, Comments::Directives);
    sc.next();
    let ok = sc.tok == Tok::Literal && sc.kind == LitKind::Str && !sc.bad && sc.lit().len() == s.len();
    ok.then(|| String::from_utf8_lossy(&unquote(s.as_bytes())).into_owned())
}

/// `parseGoEmbed`: patterns separated by spaces, of which any can be quoted.
pub fn embed_patterns(args: &str) -> Result<Vec<String>, String> {
    let mut list = vec![];
    let mut args = args.trim();
    while !args.is_empty() {
        let bad = |s: &str| format!("invalid quoted string in //go:embed: {s}");
        let end = match args.as_bytes()[0] {
            b'`' => args[1..].find('`').map(|i| i + 2).ok_or_else(|| bad(args))?,
            b'"' => {
                let mut escaped = false;
                let close = args.bytes().skip(1).position(|c| {
                    let end = c == b'"' && !escaped;
                    escaped = c == b'\\' && !escaped;
                    end
                });
                close.map(|i| i + 2).ok_or_else(|| bad(args))?
            }
            _ => args.find(char::is_whitespace).unwrap_or(args.len()),
        };
        let (word, rest) = args.split_at(end);
        list.push(if word.starts_with(['`', '"']) { unquoted(word).ok_or_else(|| bad(word))? } else { word.into() });
        if rest.starts_with(|c: char| !c.is_whitespace()) {
            return Err(bad(rest));
        }
        args = rest.trim();
    }
    Ok(list)
}

/// `pragcgo`: checks the arguments of cgo's directives.
fn cgo_directive(text: &str, err: &mut dyn FnMut(String)) {
    let f = cgo_fields(text);
    let verb = f[0].trim_start_matches("go:");
    let args = &f[1..];
    let quoted = |s: &str| s.len() >= 2 && s.starts_with('"') && s.ends_with('"');
    // A letter stands for a name, q for a quoted string.
    let shape: String = args.iter().map(|a| if quoted(a) { 'q' } else { 'n' }).collect();
    let valid = args.iter().all(|a| !quoted(a) || unquoted(a).is_some());
    let (shapes, usage): (&[&str], _) = match verb {
        "cgo_export_static" | "cgo_export_dynamic" => (&["n", "nn"], "local [remote]"),
        "cgo_import_dynamic" => (&["n", "nn", "nnq"], "local [remote [\"library\"]]"),
        "cgo_import_static" => (&["n"], "local"),
        "cgo_dynamic_linker" => (&["q"], "\"path\""),
        "cgo_ldflag" => (&["q"], "\"arg\""),
        _ => return,
    };
    if !shapes.contains(&&shape[..]) || !valid {
        return err(format!("usage: //go:{verb} {usage}"));
    }
    if verb == "cgo_ldflag" {
        return;
    }
    let names = args.iter().filter(|a| verb == "cgo_dynamic_linker" || !quoted(a));
    if let Some(a) = names.map(|a| unquoted(a).unwrap_or_else(|| a.clone())).find(|a| a.contains(',')) {
        let what = if verb == "cgo_dynamic_linker" { "path" } else { "symbol name" };
        err(format!("invalid {what} {} in //go:{verb}", quote(&a)));
    }
}

/// `pragmaFields`: splits at white space, and around quoted strings. What follows a
/// quote that is not closed is dropped.
fn cgo_fields(s: &str) -> Vec<String> {
    let (mut out, mut cur) = (vec![], String::new());
    let (mut quoted, mut escaped) = (false, false);
    for c in s.chars() {
        let plain = std::mem::take(&mut escaped);
        if quoted {
            cur.push(c);
            escaped = c == '\\' && !plain;
            if c == '"' && !plain {
                quoted = false;
                out.push(std::mem::take(&mut cur));
            }
        } else if c == '"' || matches!(c, ' ' | '\t' | '\n' | '\r') {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            if c == '"' {
                quoted = true;
                cur.push(c);
            }
        } else {
            cur.push(c);
        }
    }
    if !quoted && !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Is this without special meaning on a command line?
fn safe_arg(s: &str) -> bool {
    let ok = |(i, c): (usize, char)| c.is_ascii_alphanumeric() || "._/@".contains(c) || ("-+".contains(c) && i > 0) || !c.is_ascii();
    !s.is_empty() && !s.contains("..") && s.char_indices().all(ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embed() {
        assert_eq!(embed_patterns(" a  `b c` \"d\\\"\\x41\"").unwrap(), ["a", "b c", "d\"A"]);
        assert_eq!(embed_patterns(""), Ok(vec![]));
        for (s, rest) in [("\"x", "\"x"), ("`x", "`x"), ("\"a\"b", "b"), ("\"\\q\"", "\"\\q\"")] {
            assert_eq!(embed_patterns(s).unwrap_err(), format!("invalid quoted string in //go:embed: {rest}"));
        }
    }

    #[test]
    fn cgo() {
        assert_eq!(cgo_fields("go:x a\"b c\"d \"e"), ["go:x", "a", "\"b c\"", "d"]);
        let check = |s: &str| {
            let mut out = vec![];
            cgo_directive(s, &mut |m| out.push(m));
            out.join(";")
        };
        assert_eq!(check("go:cgo_import_dynamic a b \"c\""), "");
        assert_eq!(check("go:cgo_import_dynamic a \"c\""), "usage: //go:cgo_import_dynamic local [remote [\"library\"]]");
        assert_eq!(check("go:cgo_export_static a,b"), "invalid symbol name \"a,b\" in //go:cgo_export_static");
        assert_eq!(check("go:cgo_ldflag x"), "usage: //go:cgo_ldflag \"arg\"");
        assert!(safe_arg("libc.so.6") && !safe_arg("-l") && !safe_arg("a b") && !safe_arg("../x"));
    }
}
