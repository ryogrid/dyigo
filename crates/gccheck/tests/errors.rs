//! Messages compared with those of the official go1.27.4 compiler.

use dyigo_gccheck::{check, directives, Options};
use dyigo_syntax::SourceMap;
use dyigo_types2::{Checker, Config};
use std::{cell::RefCell, rc::Rc};

/// The errors in a package p without imports other than unsafe, as "line:col: message".
fn errors(src: &str) -> Vec<String> {
    let src = format!("package p\n{src}");
    let map = Rc::new(RefCell::new(SourceMap::default()));
    let base = map.borrow_mut().add("x.go", src.as_bytes());
    let (file, syntax) = dyigo_syntax::parse(src.as_bytes(), base, &mut 1);
    assert!(syntax.is_empty(), "{syntax:?}");
    let file = &*Box::leak(Box::new(file));
    let mut out = directives(file, &map.borrow());
    let mut c = Checker::new(Config::default(), map.clone());
    c.check_package("p", vec![file]);
    assert!(c.errors.is_empty(), "{:?}", c.errors);
    if out.is_empty() {
        out = check(&mut c, &[file], &Options { lang: "go1.27", complete: false });
    }
    out.sort_by_key(|e| e.pos);
    let map = map.borrow();
    out.iter().map(|e| format!("{}:{}: {}", map.position(e.pos).line, map.position(e.pos).col, e.msg)).collect()
}

#[test]
fn sizes() {
    let chan = "channel element type too large (>64kB)";
    for (src, want) in [
        ("type S struct {\n\ta int\n\tc chan [1 << 17]byte\n}", format!("2:6: {chan}")),
        ("type S struct{}\nfunc (s *S) M(x chan [1 << 16]byte) {}", format!("2:6: {chan}")),
        ("func f() {\n\tif y := make(chan [1 << 18]int); y != nil {\n\t}\n}", format!("3:5: {chan}")),
        ("func f() {\n\tprintln(\n\t\tlen(make(chan [1 << 19]int)))\n}", format!("2:6: {chan}")),
        ("type G[T any] struct{ c chan T }\nvar g G[[1 << 17]byte]", format!("2:6: {chan}")),
        ("func f() {\n\ttype T chan [1 << 17]int\n\tvar x T\n\t_ = x\n}", format!("3:7: {chan}")),
        ("func f() {\n\ttype T chan [1 << 17]int\n}", String::new()),
        ("type S [1 << 48]byte\ntype A [4]S", "3:6: type [4]S larger than address space".into()),
        ("var x = []int{1 << 50: 1}", "2:5: type [1125899906842625]int larger than address space".into()),
        ("func f() (r map[string][1 << 32]byte) { return nil }", "2:6: map element type too large".into()),
        ("const k = len([1 << 51]int{})\nvar x [1 << 50]struct{}", String::new()),
    ] {
        assert_eq!(errors(src).join("\n"), want, "{src}");
    }
}

#[test]
fn frames() {
    let decls = "type H [600e6]byte\nvar gl H\nfunc h() H\nfunc g(H)\nfunc two() (H, int)\nfunc v(...H)\n";
    for (src, want) in [
        ("func f(x, y H) {}", "0 MB locals + 1144 MB args"),
        ("func f(p *H) { for _, b := range *p { for range *p { println(b) } } }", ""),
        ("func f(p, q *H) { for _, b := range *p { for _, c := range *q { println(b, c) } } }", "1144 MB locals + 0 MB args"),
        ("func f(p, q *H) { for _, b := range *p { println(b) }; for _, b := range *q { println(b) } }", ""),
        ("func f() { gl = h(); gl = h() }", ""),
        ("func f() { x, n := two(); println(x[1], n) }", "572 MB locals + 0 MB args + 572 MB callee"),
        ("func f(p *H) { g(*p) }", "572 MB locals + 0 MB args + 572 MB callee"),
        ("func f(p *H) { defer g(*p); v(*p, *p) }", ""),
        ("func f() { x := []H{{1: 1}, {2: 1}}; for i := range x { println(x[i][7]) } }", "1144 MB locals + 0 MB args"),
        ("func f() []H { return []H{{1: 1}, {2: 1}} }", ""),
        ("func f(p *H) { var x, y any; x, y = *p, *p; println(x, y) }", ""),
        ("func f(m map[int]H, p, q *H) { m[1], m[2] = *p, *q }", ""),
    ] {
        let want = if want.is_empty() { vec![] } else { vec![format!("8:6: stack frame too large (>1GB): {want}")] };
        assert_eq!(errors(&format!("{decls}{src}")), want, "{src}");
    }
}

#[test]
fn directives_and_linknames() {
    for (src, want) in [
        ("//go:noinline\nvar x int", "2:3: misplaced compiler directive"),
        ("/* */ //go:noinline\nfunc f() {}", "2:9: misplaced compiler directive"),
        ("//go:systemstack\nfunc f() {}", "2:3: //go:systemstack only allowed in runtime"),
        ("//go:noescape\nfunc f() {}", "3:6: can only use //go:noescape with external func implementations"),
        ("//go:linkname f g\nfunc f() {}", "2:3: //go:linkname only allowed in Go files that import \"unsafe\""),
        (
            "import _ \"unsafe\"\n//go:linkname f p.g\nfunc f() {}\nfunc g() {}",
            "5:6: symbol p.g redeclared\n\tx.go:4:6: other declaration of symbol p.g",
        ),
        ("//go:embed a\nvar s string", "2:3: go:embed requires import \"embed\" (or import _ \"embed\", if package is not used)"),
    ] {
        assert_eq!(errors(src).join("\n"), want, "{src}");
    }
}
