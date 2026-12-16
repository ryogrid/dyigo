//! Globals that nothing can write (design/o2/03-read-only-globals.md).

use dyigo_syntax::hash::HashSet;
use dyigo_tir::*;

/// The symbols of the read-only globals.
pub(crate) fn find(p: &Program, funcs: &[Func]) -> HashSet<String> {
    let mut written: HashSet<GlobalId> = HashSet::default();
    // Assembly may write them, and may define them with DATA (design/goasm/04).
    written.extend(p.asm_globals.iter().copied());
    fn root(e: &Expr) -> Option<GlobalId> {
        match &e.kind {
            ExprKind::Global(g) => Some(*g),
            ExprKind::Field(x, _) => root(x),
            ExprKind::Index(x, _) => root(x), // only arrays are places that are parts of a global
            _ => None,
        }
    }
    fn addressed(e: &Expr, out: &mut HashSet<GlobalId>) {
        if let ExprKind::Addr(x) = &e.kind {
            out.extend(root(x));
        }
        e.children(&mut |x| addressed(x, out));
    }
    fn data(d: &Data, out: &mut HashSet<GlobalId>) {
        match d {
            Data::Addr(g) | Data::Part(g, _) | Data::Slice(g, _) => drop(out.insert(*g)),
            Data::Aggregate(v) => v.iter().for_each(|x| data(&x.1, out)),
            Data::Iface(_, x) => data(x, out),
            _ => {}
        }
    }
    for f in funcs {
        walk(&f.body, &mut |s| {
            if let Stmt::Assign(Some(place), _) = s {
                written.extend(root(place).filter(|_| place_of_global(place, &p.types)));
            }
            s.exprs(&mut |e| addressed(e, &mut written));
        });
    }
    for g in &p.globals {
        data(&g.init, &mut written);
    }
    let symbols: HashSet<&str> = written.iter().map(|g| &*p.globals[*g as usize].symbol).collect();
    let excluded = |s: &str| s.starts_with("runtime.") || s.starts_with("internal/runtime/") || s.starts_with("runtime/");
    p.globals.iter().filter(|g| !g.foreign && !excluded(&g.symbol) && !symbols.contains(&*g.symbol)).map(|g| g.symbol.clone()).collect()
}

/// Is the place the global itself or a part of it, rather than memory that it points to?
fn place_of_global(e: &Expr, types: &Types) -> bool {
    match &e.kind {
        ExprKind::Global(_) => true,
        ExprKind::Field(x, _) => place_of_global(x, types),
        ExprKind::Index(x, _) => matches!(types.ukind(x.ty), Kind::Array(..)) && place_of_global(x, types),
        _ => false,
    }
}
