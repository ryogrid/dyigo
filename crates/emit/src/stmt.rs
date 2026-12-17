//! Statements.

use crate::{null, Emit};
use dyigo_syntax::hash::HashSet;
use dyigo_tir::*;

const SLICE: &str = "{ptr, i64, i64}";
/// MapGroupSlots and MapCtrlEmpty of internal/abi.
const GROUP_SLOTS: i64 = 8;
const CTRL_EMPTY: i64 = 0x8080808080808080u64 as i64;
/// The size of runtime.zeroVal.
const ZERO_VAL: u64 = 1024;

/// A constant zero as a value of type `ll`.
fn null_for(ll: &str, v: &str) -> String {
    if ll == "ptr" { null(v).into() } else { v.into() }
}

impl Emit {
    pub(crate) fn stmts(&mut self, v: &[Stmt]) {
        // Known only for the rest of the list, and not at a label, which a jump may reach.
        let saved = self.f.after_calls.clone();
        self.stmts_in(v);
        self.f.after_calls = saved;
    }
    fn stmts_in(&mut self, v: &[Stmt]) {
        let start = self.f.after_calls.clone();
        let mut skip = 0;
        for (i, s) in v.iter().enumerate() {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if matches!(s, Stmt::Label(_)) {
                self.f.after_calls = start.clone();
            }
            self.make_copy(&v[i..]);
            self.append_in_place(&v[i..]);
            if let Some(n) = self.type_switch(&v[i..]).or_else(|| self.string_switch(&v[i..])) {
                for s in &v[i..i + n] {
                    for v in self.f.ranges.end.remove(&(s as *const Stmt)).unwrap_or_default() {
                        self.lifetime("end", v);
                    }
                }
                skip = n - 1;
                self.f.after_calls = start.clone();
                continue;
            }
            for v in self.f.ranges.begin.remove(&(s as *const Stmt)).unwrap_or_default() {
                self.lifetime("start", v);
            }
            self.stmt(s);
            for v in self.f.ranges.end.remove(&(s as *const Stmt)).unwrap_or_default() {
                if !self.f.terminated {
                    self.lifetime("end", v);
                }
            }
        }
    }

    fn lifetime(&mut self, what: &str, v: VarId) {
        if let crate::Loc::Stack { ptr, .. } = self.loc(v) {
            let size = self.p.types.size_align(self.p.vars[v as usize].ty).0;
            self.emit(&format!("call void @llvm.lifetime.{what}.p0(i64 {size}, ptr {ptr})"));
        }
    }

    /// Code and context pointers of a callee, and the receiver word of an
    /// interface method.
    fn callee(&mut self, c: &Callee) -> (String, String, Option<String>) {
        match c {
            Callee::Static(f) => (self.symbol(*f), "null".into(), None),
            Callee::Value(e) => {
                if let ExprKind::Func(f) = e.kind {
                    return (self.symbol(f), "null".into(), None);
                }
                let f = self.expr(e);
                self.check_pointer(e, &f);
                let f = null(&f).to_string();
                (self.val(&format!("load ptr, ptr {f}, !nonnull !{{}}, !noundef !{{}}")), f, None)
            }
            Callee::Known(f, e) => {
                let v = self.expr(e);
                self.check_pointer(e, &v);
                (self.symbol(*f), null(&v).to_string(), None)
            }
            Callee::Method(e, i) => {
                let v = self.expr(e);
                let (itab, data) = self.parts(e.ty, &v);
                self.nil_check(&itab);
                let slot = self.offset(&itab, 24 + 8 * *i as u64);
                // Every slot of an itab holds a method (design/llvm-hints/06).
                (self.val(&format!("load ptr, ptr {slot}, !invariant.load !{{}}, !nonnull !{{}}, !noundef !{{}}")), "null".into(), Some(data))
            }
        }
    }

    fn call(&mut self, s: *const Stmt, dsts: &[Option<VarId>], callee: &Callee, args: &[Expr]) {
        let results = match callee {
            // As the caller declares them: for a function found by its linkname that can be
            // uintptr instead of a pointer.
            Callee::Static(f) | Callee::Known(f, _) => {
                let own = self.results[*f as usize].iter().zip(dsts);
                own.map(|(t, d)| d.map_or(*t, |v| self.p.vars[v as usize].ty)).collect()
            }
            Callee::Value(e) => match self.p.types.ukind(e.ty) {
                Kind::Func(s) => s.results.clone(),
                k => unreachable!("call of {k:?}"),
            },
            Callee::Method(e, i) => {
                let Kind::Interface(m) = self.p.types.ukind(e.ty) else { unreachable!() };
                let Kind::Func(s) = self.p.types.ukind(m[*i].1) else { unreachable!() };
                s.results.clone()
            }
        };
        // Arguments are evaluated before the callee is checked for nil.
        let runtime = matches!(callee, Callee::Static(f) if self.p.funcs[*f as usize].symbol.starts_with("rt_"));
        let mut list = vec![];
        let unused = match callee {
            Callee::Static(f) => self.ipo.1.get(*f as usize).cloned().unwrap_or_default(),
            _ => vec![],
        };
        for (i, a) in args.iter().enumerate() {
            let v = self.expr(a);
            // The callee never reads it: what computes it may go (design/o5/06).
            let v = if unused.get(i) == Some(&true) { self.zero(a.ty) } else { v };
            // C functions expect extended arguments.
            let ext = match self.p.types.size_align(a.ty).0 {
                1 | 2 if runtime => if self.p.types.is_unsigned(a.ty) || self.p.types.basic(a.ty) == Some(Basic::Bool) { " zeroext" } else { " signext" },
                _ => "",
            };
            let v = self.pack(a.ty, &v);
            list.push(format!(", {}{ext} {}", self.llparam(a.ty), v));
        }
        let (code, ctx, recv) = self.callee(callee);
        if let Some(r) = recv {
            list.insert(0, format!(", ptr {r}"));
        }
        self.clear_dead(s);
        // Large results can go to their variables, unless the function could see that.
        let mut used = HashSet::default();
        args.iter().chain(match callee {
            Callee::Value(e) | Callee::Known(_, e) | Callee::Method(e, _) => Some(e),
            Callee::Static(_) => None,
        }).for_each(|e| crate::lifetime::variables(e, &mut |v| used.extend([v])));
        let mut out = vec![];
        let outs = self.outs(&results);
        for ((d, t), is_out) in dsts.iter().zip(&results).zip(&outs) {
            let direct = d.filter(|v| {
                let x = &self.p.vars[*v as usize];
                *is_out && x.ty == *t && !x.by_ref() && !x.captured && self.f.dead.is_none() && used.insert(*v)
            });
            out.push(match direct.map(|v| self.loc(v)) {
                Some(crate::Loc::Stack { ptr, volatile: false }) => Some(ptr),
                _ => None,
            });
        }
        // Wrappers make tail calls. What LLVM inlines into them must not, since tracebacks show it.
        if self.f.wrapper && self.f.inline == 0 && !matches!(callee, Callee::Static(f) if self.no_calls[*f as usize]) {
            list.push(") noinline".into());
        }
        let vals = self.call_values(&results, &code, &ctx, &list.concat(), &out);
        if code == "@\"rt_panic_nil\"" {
            return self.term("unreachable");
        }
        for ((d, v), out) in dsts.iter().zip(vals).zip(out) {
            if out.is_none() {
                self.set_dst(*d, &v);
            }
        }
    }

    /// Calls a Go function and returns its results. Those that do not fit registers are stored at the
    /// addresses `out`, if given.
    pub(crate) fn call_values(&mut self, results: &[Ty], code: &str, ctx: &str, args: &str, out: &[Option<String>]) -> Vec<String> {
        let outs = self.outs(results);
        let place = |(i, t): (usize, &Ty)| match out.get(i) {
            Some(Some(p)) => p.clone(),
            _ if outs[i] => self.temp(*t),
            _ => String::new(),
        };
        let mut vals: Vec<_> = results.iter().enumerate().map(place).collect();
        let (ret, out) = (self.llty_results(results), self.out_params(results, |i| format!(" {}", vals[i])));
        // Paths on which errors are made, or the program ends, are cold.
        const COLD: [&str; 7] = ["fmt.Errorf", "errors.New", "runtime.throw", "runtime.fatal", "runtime.fatalthrow", "sync.throw", "sync.fatal"];
        let cold = if code.strip_prefix("@\"").and_then(|c| c.strip_suffix('"')).is_some_and(|c| COLD.contains(&c)) { " cold" } else { "" };
        let args = if args.ends_with(") noinline") { args.to_string() } else { format!("{args})") };
        let s = format!("call {ret} {code}(ptr nest {ctx}{out}{args}{cold}");
        if ret == "void" {
            self.emit(&s);
        } else {
            let r = self.val(&s);
            let mut rest: Vec<_> = vals.iter_mut().filter(|v| v.is_empty()).collect();
            if let [v] = &mut rest[..] {
                **v = r;
            } else {
                for (i, v) in rest.into_iter().enumerate() {
                    *v = self.extract(&ret, &r, i);
                }
            }
        }
        let value = |((t, v), out): ((&Ty, String), bool)| match out {
            false => self.unpack_value(*t, &v),
            // The caller has no use for the value if it has said where to put it.
            true if self.big(*t) => v,
            true => self.load(*t, &v),
        };
        results.iter().zip(vals).zip(outs).map(value).collect()
    }

    /// Calls a function of the runtime for a map and a key: the variant for the key type, if there
    /// is one. Oracle: mapfast in cmd/compile/internal/walk/walk.go.
    fn map_call(&mut self, ret: &str, f: &str, map: &Expr, key: &Expr) -> String {
        let m = self.expr(map);
        let k = self.expr(key);
        let rt = self.rtype(map.ty);
        let types = &self.p.types;
        let (size, pointers) = (types.size_align(key.ty).0, types.has_pointers(key.ty));
        let small = types.size_align(types.elem(map.ty)).0 <= 128;
        let (suffix, arg) = match size {
            _ if small && types.is_string(key.ty) => ("_faststr", format!("{{ptr, i64}} {k}")),
            4 | 8 if small && self.regular_memory(key.ty) => {
                let ptr = pointers && f == "mapassign";
                let ll = if ptr { "ptr".to_string() } else { format!("i{}", size * 8) };
                let v = if self.llty(key.ty) == ll {
                    null_for(&ll, &k)
                } else if self.llty(key.ty) == "ptr" {
                    self.val(&format!("ptrtoint ptr {} to i64", null(&k)))
                } else {
                    let p = self.spill(key.ty, &k);
                    self.val(&format!("load {ll}, ptr {p}, align {}", self.p.types.size_align(key.ty).1))
                };
                (if ptr { "_fast64ptr" } else if size == 4 { "_fast32" } else { "_fast64" }, format!("{ll} {v}"))
            }
            _ => ("", format!("ptr {}", self.spill(key.ty, &k))),
        };
        let (lookup, result) = (f.starts_with("mapaccess"), if f == "mapaccess1" { "nonnull " } else { "" });
        let e = if lookup { self.effects(crate::Effects::Read) } else { "" };
        let call = format!("call {result}{ret} @\"runtime.{f}{suffix}\"(ptr nest null, ptr {rt}, ptr {}, {arg}){e}", null(&m));
        if ret == "void" {
            self.emit(&call);
            return String::new();
        }
        self.val(&call)
    }

    /// `P = append(P, ...)` with `P` in memory (design/o3/02-append-in-place.md): notes the assignment, which the append then does.
    fn append_in_place(&mut self, list: &[Stmt]) {
        let Some(Stmt::Append { dst, slice, .. }) = list.first() else { return };
        if self.f.dead.is_some() || !slice.is_place() || matches!(slice.kind, ExprKind::Var(_)) && !self.p.vars[match slice.kind { ExprKind::Var(v) => v, _ => unreachable!() } as usize].heap {
            return;
        }
        let next = list[1..].iter().find(|s| !matches!(s, Stmt::At(_)));
        if let Some(a @ Stmt::Assign(Some(p), Expr { kind: ExprKind::Var(v), .. })) = next {
            if v == dst && same_place(p, slice) && self.word_of_field(p).is_none() && !self.is_volatile(p) {
                self.f.in_place = Some(a as *const Stmt);
            }
        }
    }

    /// `m := make([]T, n); copy(m, s)` (design/o2/07-make-copy.md): notes the pair, which `stmt` then emits as one call of
    /// runtime.makeslicecopy. Oracle: orderMakeSliceCopy in cmd/compile/internal/walk/order.go.
    fn make_copy(&mut self, list: &[Stmt]) {
        let Some(Stmt::MakeSlice { dst: t, len, cap, mem: Storage::Heap }) = list.first() else { return };
        let same = match (&len.kind, &cap.kind) {
            (ExprKind::Var(a), ExprKind::Var(b)) => a == b,
            (ExprKind::Int(a), ExprKind::Int(b)) => a == b,
            _ => false,
        };
        if !same {
            return;
        }
        let mut rest = list[1..].iter().filter(|s| !matches!(s, Stmt::At(_)));
        let mut next = rest.next();
        let mut m = *t;
        match next {
            Some(Stmt::Declare(v, Expr { kind: ExprKind::Var(u), .. })) | Some(Stmt::Assign(Some(Expr { kind: ExprKind::Var(v), .. }), Expr { kind: ExprKind::Var(u), .. }))
                if *u == *t && !self.p.vars[*v as usize].by_ref() =>
            {
                m = *v;
                next = rest.next();
            }
            _ => {}
        }
        let Some(copy @ Stmt::Copy { to: Expr { kind: ExprKind::Var(to), .. }, from, .. }) = next else { return };
        // A variable or a constant: evaluating it earlier changes nothing. The element types are identical (or bytes and a string).
        let source = match &from.kind {
            ExprKind::Var(u) => *u != m && *u != *t,
            ExprKind::Str(_) => true,
            _ => false,
        };
        if *to == m && source {
            self.f.fused = Some((&list[0] as *const Stmt, copy as *const Stmt, from.clone(), String::new()));
        }
    }

    /// A run of tests of a type switch for concrete types, searched by the hash of the type (design/o2/04-type-switches.md).
    /// Returns the number of statements done.
    fn type_switch(&mut self, list: &[Stmt]) -> Option<usize> {
        const MIN: usize = 5;
        let test = |s: &Stmt| match s {
            Stmt::If(Expr { kind: ExprKind::TypeIs(x, t), .. }, then, els) if els.is_empty() => match (&x.kind, &then[..]) {
                (ExprKind::Var(v), [Stmt::Goto(l)]) if !self.p.types.is_interface(*t) => Some((*v, x.ty, *t, *l)),
                _ => None,
            },
            _ => None,
        };
        let (x, it, ..) = test(list.first()?)?;
        let run: Vec<_> = list.iter().map_while(|s| test(s).filter(|c| c.0 == x)).collect();
        if run.len() < MIN {
            return None;
        }
        let collide = std::env::var_os("DYIGO_SAME_HASH").is_some(); // for tests: all in one bucket
        let hash = |e: &Self, t: Ty| if collide { 0 } else { e.type_hash(t) as u32 };
        // Buckets by hash, each in the order of the source, without types that came before.
        let mut buckets: Vec<(u32, Vec<(Ty, LabelId)>)> = vec![];
        let mut seen = HashSet::default();
        for (_, _, t, l) in &run {
            if !seen.insert(*t) {
                continue;
            }
            let h = hash(self, *t);
            match buckets.iter_mut().find(|b| b.0 == h) {
                Some(b) => b.1.push((*t, *l)),
                None => buckets.push((h, vec![(*t, *l)])),
            }
        }
        let v = self.load_var(x);
        let word = self.type_word(it, &v);
        let after = self.new_label("after");
        let some = self.new_label("typed");
        let nil = self.val(&format!("icmp eq ptr {word}, null"));
        self.cond_br(&nil, &after, &some);
        self.label(&some);
        // The hash of the type. That of itabs made at run time is 0, unlike gc, which makes all that type switches need.
        let a = self.offset(&word, 16);
        let h = if collide { "0".to_string() } else { self.val(&format!("load i32, ptr {a}, !invariant.load !{{}}")) };
        // A few bits of the hash that tell the cases apart make a jump table (tryJumpTable in gc's walk/switch.go).
        let n = buckets.len();
        let bits = (usize::BITS - (n - 1).leading_zeros()).max(1);
        let narrow = (bits..=bits + 2).find_map(|b| (0..=32 - b).find(|s| {
            let keys: HashSet<u32> = buckets.iter().map(|x| (x.0 >> s) & ((1 << b) - 1)).collect();
            keys.len() == n
        }).map(|s| (s, b)));
        let (key, of): (String, Box<dyn Fn(u32) -> u32>) = match narrow {
            Some((s, b)) => {
                let k = self.val(&format!("lshr i32 {h}, {s}"));
                (self.val(&format!("and i32 {k}, {}", (1u32 << b) - 1)), Box::new(move |x: u32| (x >> s) & ((1 << b) - 1)))
            }
            None => (h, Box::new(|x| x)),
        };
        let labels: Vec<_> = buckets.iter().map(|_| self.new_label("bucket")).collect();
        let cases: Vec<_> = buckets.iter().zip(&labels).map(|(b, l)| format!("i32 {}, label %{l}", of(b.0) as i32)).collect();
        self.term(&format!("switch i32 {key}, label %{after} [{}]", cases.join(" ")));
        for ((_, types), l) in buckets.iter().zip(&labels) {
            self.label(l);
            for (t, target) in types {
                let rt = self.rtype(*t);
                let c = self.val(&format!("icmp eq ptr {word}, {rt}"));
                let next = self.new_label("next");
                self.cond_br(&c, &format!("L{target}.go"), &next);
                self.label(&next);
            }
            self.br(&after);
        }
        self.label(&after);
        Some(run.len())
    }

    /// A run of tests of a switch for constant strings: by length, then by words (design/o2/06-string-switches.md).
    /// Returns the number of statements done.
    fn string_switch(&mut self, list: &[Stmt]) -> Option<usize> {
        const MIN: usize = 6;
        let test = |s: &Stmt| match s {
            Stmt::If(Expr { kind: ExprKind::Compare(CmpOp::Eq, x, c), .. }, then, els) if els.is_empty() => match (&x.kind, &c.kind, &then[..]) {
                (ExprKind::Var(v), ExprKind::Str(b), [Stmt::Goto(l)]) if self.p.types.is_string(x.ty) => Some((*v, x.ty, b.clone(), *l)),
                _ => None,
            },
            _ => None,
        };
        let (x, t, ..) = test(list.first()?)?;
        let run: Vec<_> = list.iter().map_while(|s| test(s).filter(|c| c.0 == x)).collect();
        if run.len() < MIN {
            return None;
        }
        // By length, each in the order of the source, without cases equal to earlier ones.
        let mut buckets: Vec<(usize, Vec<(Vec<u8>, LabelId)>)> = vec![];
        for (_, _, b, l) in &run {
            match buckets.iter_mut().find(|x| x.0 == b.len()) {
                Some(x) if x.1.iter().any(|c| c.0 == *b) => {}
                Some(x) => x.1.push((b.clone(), *l)),
                None => buckets.push((b.len(), vec![(b.clone(), *l)])),
            }
        }
        let v = self.load_var(x);
        let (p, n) = self.parts(t, &v);
        let after = self.new_label("after");
        let labels: Vec<_> = buckets.iter().map(|_| self.new_label("length")).collect();
        let cases: Vec<_> = buckets.iter().zip(&labels).map(|(b, l)| format!("i64 {}, label %{l}", b.0)).collect();
        self.term(&format!("switch i64 {n}, label %{after} [{}]", cases.join(" ")));
        // Little-endian words of up to 8 bytes.
        let word = |b: &[u8]| b.iter().rev().fold(0u64, |w, c| w << 8 | *c as u64);
        for ((len, strings), l) in buckets.iter().zip(&labels) {
            self.label(l);
            let len = *len;
            // What is loaded: up to 8 bytes at 0, and for longer strings the last 8 bytes.
            let first = len.min(8);
            let ty = format!("i{}", 8 * first);
            let a = if len > 0 { Some(self.val(&format!("load {ty}, ptr {p}, align 1"))) } else { None };
            let b = if len > 8 {
                let q = self.offset(&p, len as u64 - 8);
                Some(self.val(&format!("load i64, ptr {q}, align 1")))
            } else {
                None
            };
            for (s, target) in strings {
                let mut c = "true".to_string();
                if let Some(a) = &a {
                    c = self.val(&format!("icmp eq {ty} {a}, {}", word(&s[..first]) as i64));
                }
                if let Some(b) = &b {
                    let d = self.val(&format!("icmp eq i64 {b}, {}", word(&s[len - 8..]) as i64));
                    c = self.val(&format!("and i1 {c}, {d}"));
                }
                if len > 16 {
                    // The bytes between the first and the last word.
                    let (go, next) = (self.new_label("rest"), self.new_label("next"));
                    self.cond_br(&c, &go, &next);
                    self.label(&go);
                    let lit = self.bytes(&s[8..len - 8]);
                    let q = self.offset(&p, 8);
                    let r = self.val(&format!("call i32 @memcmp(ptr {q}, ptr {lit}, i64 {})", len - 16));
                    let e = self.val(&format!("icmp eq i32 {r}, 0"));
                    self.cond_br(&e, &format!("L{target}.go"), &next);
                    self.label(&next);
                    continue;
                }
                let next = self.new_label("next");
                self.cond_br(&c, &format!("L{target}.go"), &next);
                self.label(&next);
            }
            self.br(&after);
        }
        self.label(&after);
        Some(run.len())
    }

    fn stmt(&mut self, s: &Stmt) {
        self.f.old_temps = self.f.temps.len();
        if self.f.dead.is_some() || matches!(s, Stmt::At(_) | Stmt::If(..) | Stmt::Loop { .. } | Stmt::Block { .. } | Stmt::Inlined { .. }) {
            return self.stmt_at(s);
        }
        self.f.scoped = Some(vec![]);
        self.stmt_at(s);
        for (size, a) in self.f.scoped.take().unwrap() {
            if !self.f.terminated {
                self.emit(&format!("call void @llvm.lifetime.end.p0(i64 {size}, ptr {a})"));
            }
        }
    }
    fn stmt_at(&mut self, s: &Stmt) {
        match s {
            Stmt::At(pos) => {
                self.set_pos(*pos);
            }
            Stmt::Declare(v, e) => {
                let var = &self.p.vars[*v as usize];
                if !var.reassigned && !var.by_ref() && self.not_nil(e) {
                    self.f.not_nil.insert(*v);
                }
                let x = self.expr(e);
                self.declare(*v, &x);
            }
            Stmt::Assign(None, e) => {
                self.expr(e);
            }
            Stmt::Assign(..) if self.f.stored.is_some_and(|x| std::ptr::eq(x, s)) => {
                self.f.stored = None; // done by the append
            }
            Stmt::Assign(Some(p), e) => {
                let v = self.expr(e);
                if let Some(word) = self.word_of_field(p) {
                    return self.store_field(word, &v, p.ty);
                }
                let a = self.addr(p);
                if self.store_resliced(p, e, &v, &a) {
                    return;
                }
                let volatile = self.is_volatile(p);
                self.store_volatile(p.ty, &v, &a, volatile);
            }
            Stmt::Call { dsts, callee, args, .. } => {
                self.call(s, dsts, callee, args);
                if let Callee::Static(g) = callee {
                    for (i, a) in args.iter().enumerate() {
                        if let (ExprKind::Var(v), Some(true)) = (&a.kind, self.checked.get(*g as usize).and_then(|c| c.get(i))) {
                            let x = &self.p.vars[*v as usize];
                            if !x.reassigned && !x.by_ref() {
                                self.f.after_calls.insert(*v);
                            }
                        }
                    }
                }
            }
            Stmt::If(c, a, b) => {
                let c = self.cond(c);
                let (t, f, end) = (self.new_label("then"), self.new_label("else"), self.new_label("endif"));
                let weights = self.branch_weights(a, b);
                self.cond_br_weighted(&c, &t, if b.is_empty() { &end } else { &f }, weights);
                self.label(&t);
                self.stmts(a);
                if !b.is_empty() {
                    if !self.f.terminated {
                        self.br(&end);
                    }
                    self.label(&f);
                    self.stmts(b);
                }
                self.label(&end);
            }
            Stmt::Loop { label, body, post } => {
                self.f.loops = true;
                let top = format!("L{label}.top");
                self.label(&top);
                self.stmts(body);
                self.label(&format!("L{label}.cont"));
                if post.is_empty() {
                    // Loops of the form `for cond {}` read memory again in each round, as gc's code does, so that waiting for a
                    // variable that another goroutine sets ends (risk R4, design/o4/07-racy-accesses.md). No instruction.
                    self.emit("call void asm sideeffect \"\", \"~{memory}\"()");
                }
                self.stmts(post);
                self.br(&top);
                self.label(&format!("L{label}.brk"));
            }
            Stmt::Block { label, body } => {
                self.stmts(body);
                self.label(&format!("L{label}.brk"));
            }
            Stmt::Inlined { func, body } => self.inlined(*func, body),
            Stmt::Break(l) => self.br(&format!("L{l}.brk")),
            Stmt::Continue(l) => self.br(&format!("L{l}.cont")),
            Stmt::Label(l) => self.label(&format!("L{l}.go")),
            Stmt::Goto(l) => self.br(&format!("L{l}.go")),
            Stmt::Return => self.br(if self.f.has_frame { "deferreturn" } else { "return" }),
            Stmt::Defer { frame, closure, direct, mem } => {
                let c = self.expr(closure);
                let f = self.load_var(*frame);
                if *mem == Storage::Stack {
                    let d = self.alloca_ll("[3 x i64]", 8);
                    self.emit(&format!("call void @rt_defer_in(ptr {d}, ptr {f}, ptr {}, i8 zeroext {})", null(&c), *direct as u8));
                    if let (Some(open), ExprKind::Closure(t) | ExprKind::Func(t)) = (self.f.open.as_mut(), &closure.kind) {
                        open.push((d, *t, *direct));
                    }
                    return;
                }
                let record = self.p.types.mk(Kind::Array(3, Basic::UnsafePointer.ty()));
                let d = self.new_object(record);
                self.emit(&format!("call void @rt_defer_in(ptr {d}, ptr {f}, ptr {}, i8 zeroext {})", null(&c), *direct as u8));
            }
            // A callee that cannot recover does not look at the handshake (design/o2/01-defers.md).
            Stmt::DeferCallee(Callee::Static(g) | Callee::Known(g, _)) if !self.defers.may_recover[*g as usize] => {}
            Stmt::DeferCallee(_) if self.defers.quiet.contains(&self.f.id) => {}
            Stmt::DeferCallee(c) => {
                let (code, ..) = self.callee(c);
                self.emit(&format!("call void @rt_defer_callee(ptr {code})"));
            }
            Stmt::Forward { wrapper, .. } if !self.defers.may_recover[*wrapper as usize] => {}
            Stmt::Forward { wrapper, callee } => {
                let (code, ..) = self.callee(callee);
                let w = self.symbol(*wrapper);
                self.emit(&format!("call void @rt_defer_forward(ptr {w}, ptr {code})"));
            }
            Stmt::Go(c) => {
                let c = self.expr(c);
                // Goroutines of the runtime do not count as those of the program (isSystemGoroutine).
                let system = self.p.funcs[self.f.id as usize].symbol.starts_with("runtime.");
                self.emit(&format!("call void @rt_go{}(ptr {})", if system { "_system" } else { "" }, null(&c)));
            }
            Stmt::Recover { dst, token } => {
                let t = token.map_or("null".into(), |t| self.load_var(t));
                let v = self.val(&format!("call {{ptr, ptr}} @rt_recover(ptr {t})"));
                self.set_dst(*dst, &v);
            }
            Stmt::Panic(e) => {
                let v = self.expr(e);
                self.emit(&format!("call void @\"runtime.gopanic\"(ptr nest null, {{ptr, ptr}} {v}){}", crate::panics()));
                self.term("unreachable");
            }
            Stmt::Print { args, newline } => {
                let vals: Vec<_> = args.iter().map(|a| self.expr(a)).collect();
                self.emit("call void @rt_print_lock()");
                for (i, (a, v)) in args.iter().zip(vals).enumerate() {
                    if i > 0 && *newline {
                        self.print_text(b" ");
                    }
                    self.print(&v, a.ty);
                }
                if *newline {
                    self.print_text(b"\n");
                }
                self.emit("call void @rt_print_unlock()");
            }
            Stmt::Send(c, v) => {
                let x = self.expr(v);
                let p = self.spill(v.ty, &x);
                let c = self.expr(c);
                self.emit(&format!("call void @\"runtime.chansend1\"(ptr nest null, ptr {}, ptr {p})", null(&c)));
            }
            Stmt::Recv { dst, ok, chan } => {
                let c = self.expr(chan);
                let p = dst.map_or("null".into(), |d| self.dst_addr(d));
                if ok.is_some() {
                    let r = self.val(&format!("call i8 @\"runtime.chanrecv2\"(ptr nest null, ptr {}, ptr {p})", null(&c)));
                    self.set_dst(*ok, &r);
                } else {
                    self.emit(&format!("call void @\"runtime.chanrecv1\"(ptr nest null, ptr {}, ptr {p})", null(&c)));
                }
            }
            Stmt::Select { cases, default, chosen, ok } => self.select(cases, *default, *chosen, *ok),
            Stmt::Close(c) => {
                let c = self.expr(c);
                self.emit(&format!("call void @\"runtime.closechan\"(ptr nest null, ptr {})", null(&c)));
            }
            Stmt::TypeAssert { dst, ok, x } => self.type_assert(*dst, *ok, x),
            Stmt::MakeSlice { dst, len, .. } if self.f.fused.as_ref().is_some_and(|f| std::ptr::eq(f.0, s)) => {
                let from = self.f.fused.as_ref().unwrap().2.clone();
                let t = self.p.vars[*dst as usize].ty;
                let n = self.int(len);
                let v = self.expr(&from);
                let (p, m) = self.parts(from.ty, &v);
                let rt = self.rtype(self.p.types.elem(t));
                let (r, e) = (self.fresh_result(), self.effects(crate::Effects::Hidden));
                let a = self.val(&format!("call {r} ptr @\"runtime.makeslicecopy\"(ptr nest null, ptr {rt}, i64 {n}, i64 {m}, ptr {}){e}", null(&p)));
                let v = self.aggregate(SLICE, &[("ptr", &a), ("i64", &n), ("i64", &n)]);
                self.set_dst(Some(*dst), &v);
                let copied = self.val(&format!("call i64 @llvm.smin.i64(i64 {n}, i64 {m})"));
                self.f.fused.as_mut().unwrap().3 = copied;
            }
            Stmt::Copy { dst, .. } if self.f.fused.as_ref().is_some_and(|f| std::ptr::eq(f.1, s)) => {
                let copied = self.f.fused.take().unwrap().3;
                self.set_dst(*dst, &copied);
            }
            Stmt::MakeSlice { dst, len, cap, mem } => {
                let (n, c) = (self.int(len), self.int(cap));
                let v = self.make_slice(self.p.vars[*dst as usize].ty, &n, &c, *mem);
                self.set_dst(Some(*dst), &v);
            }
            Stmt::MakeMap { dst, hint, mem } => {
                let v = self.make_map(self.p.vars[*dst as usize].ty, hint.as_ref(), *mem);
                self.set_dst(Some(*dst), &v);
            }
            Stmt::MakeChan { dst, size } => {
                let rt = self.rtype(self.p.vars[*dst as usize].ty);
                let n = size.as_ref().map_or("0".into(), |n| self.int(n));
                let (r, e) = (self.fresh_result(), self.effects(crate::Effects::Hidden));
                let v = self.val(&format!("call {r} ptr @\"runtime.makechan\"(ptr nest null, ptr {rt}, i64 {n}){e}"));
                self.set_dst(Some(*dst), &v);
            }
            Stmt::MapGet { dst, ok, map, key } => {
                let t = self.p.types.elem(map.ty);
                if ok.is_none() && self.p.types.size_align(t).0 <= ZERO_VAL {
                    // If the key is missing this is the address of runtime.zeroVal.
                    let p = self.map_call("ptr", "mapaccess1", map, key);
                    let v = self.load(t, &p);
                    return self.set_dst(*dst, &v);
                }
                let r = self.map_call("{ptr, i8}", "mapaccess2", map, key);
                let p = self.extract("{ptr, i8}", &r, 0);
                let found = self.extract("{ptr, i8}", &r, 1);
                let found = self.val(&format!("icmp ne i8 {found}, 0"));
                if dst.is_some() {
                    let t = self.p.types.elem(map.ty);
                    let zero = self.zero(t);
                    self.set_dst(*dst, &zero);
                    let (a, b) = (self.new_label("found"), self.new_label("done"));
                    self.cond_br(&found, &a, &b);
                    self.label(&a);
                    let v = self.load(t, &p);
                    self.set_dst(*dst, &v);
                    self.label(&b);
                }
                if ok.is_some() {
                    let v = self.from_i1(&found);
                    self.set_dst(*ok, &v);
                }
            }
            Stmt::MapSet { map, key, value } => {
                let v = self.expr(value);
                let p = self.map_call("ptr", "mapassign", map, key);
                self.store(value.ty, &v, &p);
            }
            Stmt::MapSlot { dst, map, key } => {
                let p = self.map_call("ptr", "mapassign", map, key);
                self.set_dst(Some(*dst), &p);
            }
            Stmt::MapDelete { map, key } => {
                self.map_call("void", "mapdelete", map, key);
            }
            Stmt::Clear(x) => {
                let v = self.expr(x);
                if let Kind::Slice(e) = *self.p.types.ukind(x.ty) {
                    let (p, n) = self.parts(x.ty, &v);
                    let size = self.p.types.size_align(e).0;
                    let bytes = self.val(&format!("mul nuw i64 {n}, {size}"));
                    self.clear_elements(e, &p, &bytes);
                } else {
                    let rt = self.rtype(x.ty);
                    self.emit(&format!("call void @\"runtime.mapclear\"(ptr nest null, ptr {rt}, ptr {})", null(&v)));
                }
            }
            Stmt::Append { dst, slice, elems, spread, mem } => self.append(*dst, slice, elems, spread.as_ref(), *mem),
            Stmt::Extend { dst, slice, by } => self.extend_slice(*dst, slice, by),
            Stmt::KeepAlive(v) => {
                for x in v {
                    let v = self.expr(x);
                    self.emit(&format!("call void asm sideeffect \"\", \"r,~{{memory}}\"(ptr {v})"));
                }
            }
            Stmt::Copy { dst, to, from } => {
                let el = self.p.types.elem(to.ty);
                let size = self.p.types.size_align(el).0;
                let (d, s) = (self.expr(to), self.expr(from));
                let ((dp, dn), (sp, sn)) = (self.parts(to.ty, &d), self.parts(from.ty, &s));
                let n = if self.p.types.has_pointers(el) {
                    self.typed_copy(el, &dp, &dn, &sp, &sn)
                } else {
                    let n = self.val(&format!("call i64 @llvm.smin.i64(i64 {dn}, i64 {sn})"));
                    let bytes = self.val(&format!("mul nuw i64 {n}, {size}"));
                    self.emit(&format!("call void @\"runtime.memmove\"(ptr nest null, ptr {dp}, ptr {sp}, i64 {bytes})"));
                    n
                };
                self.set_dst(*dst, &n);
            }
            Stmt::MapIterInit { it, map } => {
                let m = self.expr(map);
                let p = self.var_addr(*it).0;
                let zero = self.zero(types::MAP_ITER);
                self.store(types::MAP_ITER, &zero, &p);
                let rt = self.rtype(map.ty);
                self.emit(&format!("call void @\"runtime.rtMapIterInit\"(ptr nest null, ptr {rt}, ptr {}, ptr {p})", null(&m)));
            }
            Stmt::MapIterNext { it, more, key, value } => {
                let p = self.var_addr(*it).0;
                self.emit(&format!("call void @\"runtime.mapIterNext\"(ptr nest null, ptr {p})"));
                // A nil key is the end.
                let kp = self.val(&format!("load ptr, ptr {p}"));
                let c = self.val(&format!("icmp ne ptr {kp}, null"));
                let m = self.from_i1(&c);
                self.set_dst(Some(*more), &m);
                let (a, b) = (self.new_label("entry"), self.new_label("done"));
                self.cond_br(&c, &a, &b);
                self.label(&a);
                for (v, off) in [(key, 0), (value, 8)] {
                    let Some(v) = v else { continue };
                    let a = self.offset(&p, off);
                    let q = self.val(&format!("load ptr, ptr {a}"));
                    let x = self.load(self.p.vars[*v as usize].ty, &q);
                    self.set_dst(Some(*v), &x);
                }
                self.label(&b);
            }
            Stmt::DecodeRune { s, pos, rune, width } => {
                let v = self.expr(s);
                let (p, n) = self.parts(s.ty, &v);
                let i = self.expr(pos);
                let q = self.val(&format!("getelementptr i8, ptr {p}, i64 {i}"));
                let c = self.val(&format!("load i8, ptr {q}"));
                let c0 = self.val(&format!("zext i8 {c} to i32"));
                let ascii = self.val(&format!("icmp ult i8 {c}, 128"));
                let (slow, done) = (self.new_label("rune"), self.new_label("done"));
                let from = self.here();
                self.cond_br(&ascii, &done, &slow);
                self.label(&slow);
                let r = self.val(&format!("call i64 @rt_decode_rune(ptr {p}, i64 {n}, i64 {i})"));
                let w1 = self.val(&format!("lshr i64 {r}, 32"));
                let r1 = self.val(&format!("trunc i64 {r} to i32"));
                self.label(&done);
                let w = self.val(&format!("phi i64 [1, %{from}], [{w1}, %{slow}]"));
                let r = self.val(&format!("phi i32 [{c0}, %{from}], [{r1}, %{slow}]"));
                self.set_dst(Some(*rune), &r);
                self.set_dst(Some(*width), &w);
            }
            Stmt::PanicRangeState(e) => {
                let v = self.expr(e);
                self.emit(&format!("call void @rt_panic_range_state(ptr nest null, i64 {v}){}", crate::panics()));
                self.term("unreachable");
            }
        }
    }

    /// How often the two sides of an `if` run, in samples. Without an else part that is only known if
    /// the first never does while the function is busy.
    fn branch_weights(&mut self, a: &[Stmt], b: &[Stmt]) -> (i64, i64) {
        if self.profile.is_none() {
            return (0, 0);
        }
        let (x, y) = (self.weight(a), self.weight(b));
        if b.is_empty() && x == 0 {
            let name = if self.f.inline > 0 { &self.f.inlines[self.f.inline - 1].name } else { &self.f.name };
            return (0, self.profile.as_ref().map_or(0, |p| p.weight(name)));
        }
        if b.is_empty() { (0, 0) } else { (x, y) }
    }

    /// An integer expression extended to 64 bits. Values that do not fit int
    /// become negative, which the runtime rejects.
    fn int(&mut self, e: &Expr) -> String {
        let v = self.expr(e);
        self.extend(&v, e.ty)
    }

    fn type_assert(&mut self, dst: Option<VarId>, ok: Option<VarId>, x: &Expr) {
        let t = dst.map(|d| self.p.vars[d as usize].ty).expect("type assertion has a destination");
        let v = self.expr(x);
        let w = self.type_word(x.ty, &v);
        let (_, d) = self.parts(x.ty, &v);
        let (hit, word) = self.type_matches(&w, t);
        let (good, done) = (self.new_label("good"), self.new_label("done"));
        if let Some(ok) = ok {
            let zero = self.zero(t);
            self.set_dst(dst, &zero);
            let o = self.from_i1(&hit);
            self.set_dst(Some(ok), &o);
            self.cond_br(&hit, &good, &done);
        } else {
            let bad = self.new_label("bad");
            self.cond_br(&hit, &good, &bad);
            self.label(&bad);
            let (st, wt) = (self.rtype(x.ty), self.rtype(t));
            self.emit(&format!("call void @rt_panic_assert(ptr nest null, ptr {st}, ptr {w}, ptr {wt}){}", crate::panics()));
            self.term("unreachable");
        }
        self.label(&good);
        let u = self.unpack(&d, &word, t);
        self.set_dst(dst, &u);
        self.label(&done);
    }

    /// Oracle: walkMakeSlice in cmd/compile/internal/walk/builtin.go.
    fn make_slice(&mut self, t: Ty, n: &str, c: &str, mem: Storage) -> String {
        let el = self.p.types.elem(t);
        let rt = self.rtype(el);
        let size = self.p.types.size_align(el).0;
        // In the frame: an array of the constant size, or a small one for small sizes.
        let fixed = c.parse::<u64>().ok();
        // make([]T, 0): no memory, as gc for those that escape (design/o3/11-small-ones.md).
        if fixed == Some(0) && n == "0" {
            return self.aggregate(SLICE, &[("ptr", "@rt_zerobase"), ("i64", "0"), ("i64", "0")]);
        }
        let room = fixed.unwrap_or(MAX_VARIABLE / size.max(1));
        let (r, e) = (self.fresh_result(), self.effects(crate::Effects::Hidden));
        let call = format!("call {r} ptr @\"runtime.makeslice\"(ptr nest null, ptr {rt}, i64 {n}, i64 {c}){e}");
        if !matches!(mem, Storage::Stack | Storage::Caller(_)) || room == 0 {
            let p = self.val(&call);
            return self.aggregate(SLICE, &[("ptr", &p), ("i64", n), ("i64", c)]);
        }
        let array = self.p.types.mk(Kind::Array(room as i64, el));
        let (stack, heap, done) = (self.new_label("stack"), self.new_label("heap"), self.new_label("done"));
        let mut ok = self.val(&format!("icmp ule i64 {n}, {c}"));
        if fixed.is_none() {
            let small = self.val(&format!("icmp ule i64 {c}, {room}"));
            ok = self.val(&format!("and i1 {ok}, {small}"));
        }
        self.cond_br(&ok, &stack, &heap);
        self.label(&stack);
        let p = self.object(array, mem);
        let from = self.here();
        self.br(&done);
        self.label(&heap);
        let q = if fixed.is_some() {
            self.val(&call);
            self.term("unreachable"); // it has panicked
            None
        } else if !self.p.types.has_pointers(el) {
            // Too large for the frame: the array from the heap is kept in the frame and used again, cleared, while it is large
            // enough. Storage on the stack means that each evaluation may get the same memory (design/o5/09).
            let slot = self.alloca_ll("{ptr, i64}", 8);
            self.f.allocas.push_str(&format!("  store {{ptr, i64}} zeroinitializer, ptr {slot}\n"));
            let cached = self.val(&format!("load ptr, ptr {slot}"));
            let at = self.offset(&slot, 8);
            let room = self.val(&format!("load i64, ptr {at}"));
            let (reuse, fresh, join) = (self.new_label("reuse"), self.new_label("fresh"), self.new_label("join"));
            let fits = self.val(&format!("icmp ule i64 {c}, {room}"));
            let ok_n = self.val(&format!("icmp ule i64 {n}, {c}"));
            let fits = self.val(&format!("and i1 {ok_n}, {fits}"));
            self.cond_br(&fits, &reuse, &fresh);
            self.label(&reuse);
            let bytes = self.val(&format!("mul nuw i64 {c}, {size}"));
            self.emit(&format!("call void @llvm.memset.p0.i64(ptr align 8 {cached}, i8 0, i64 {bytes}, i1 false)"));
            self.br(&join);
            self.label(&fresh);
            let new = self.val(&call);
            self.emit(&format!("store ptr {new}, ptr {slot}"));
            self.emit(&format!("store i64 {c}, ptr {at}"));
            self.br(&join);
            self.label(&join);
            Some(self.val(&format!("phi ptr [{cached}, %{reuse}], [{new}, %{fresh}]")))
        } else {
            Some(self.val(&call))
        };
        let last = self.here();
        if q.is_some() {
            self.br(&done);
        }
        self.label(&done);
        let p = match q {
            Some(q) => self.val(&format!("phi ptr [{p}, %{from}], [{q}, %{last}]")),
            None => p,
        };
        self.aggregate(SLICE, &[("ptr", &p), ("i64", n), ("i64", c)])
    }

    /// Oracle: walkMakeMap in cmd/compile/internal/walk/builtin.go.
    fn make_map(&mut self, t: Ty, hint: Option<&Expr>, mem: Storage) -> String {
        let n = hint.map_or("0".into(), |n| self.int(n));
        let small = n.parse::<i64>().map(|n| n <= GROUP_SLOTS);
        if mem != Storage::Stack {
            if small == Ok(true) {
                let (r, e) = (self.fresh_result(), self.effects(crate::Effects::Hidden));
                return self.val(&format!("call {r} ptr @\"runtime.makemap_small\"(ptr nest null){e}"));
            }
            let rt = self.rtype(t);
            return self.val(&format!("call ptr @\"runtime.makemap\"(ptr nest null, ptr {rt}, i64 {n}, ptr null)"));
        }
        // internal/runtime/maps.Map: used, seed, dirPtr and others.
        let m = self.alloca_ll("[6 x i64]", 8);
        self.clear(&m, 48);
        if small != Ok(false) {
            let (group, done) = (self.new_label("group"), self.new_label("done"));
            let c = self.val(&format!("icmp sle i64 {n}, {GROUP_SLOTS}"));
            self.cond_br(&c, &group, &done);
            self.label(&group);
            let Kind::Map(k, v) = *self.p.types.ukind(t) else { unreachable!() };
            let g = self.map_group(k, v).1;
            let g = self.object(g, mem);
            self.emit(&format!("store i64 {CTRL_EMPTY}, ptr {g}"));
            let dir = self.offset(&m, 16);
            self.emit(&format!("store ptr {g}, ptr {dir}"));
            self.label(&done);
        }
        if small == Ok(true) {
            let seed = self.val(&format!("call i64 @\"runtime.rand\"(ptr nest null){}", self.effects(crate::Effects::Hidden)));
            let p = self.offset(&m, 8);
            self.emit(&format!("store i64 {seed}, ptr {p}"));
        } else {
            let rt = self.rtype(t);
            self.emit(&format!("call ptr @\"runtime.makemap\"(ptr nest null, ptr {rt}, i64 {n}, ptr {m})"));
        }
        m
    }

    fn append(&mut self, dst: VarId, slice: &Expr, elems: &[Expr], spread: Option<&Expr>, mem: Storage) {
        let t = slice.ty;
        // In place: the header is stored into the slice's own memory, before the elements (design/o3/02-append-in-place.md).
        let mut place = None;
        if let Some(a) = self.f.in_place.take() {
            let addr = self.addr(slice);
            if !self.on_stack(&addr) {
                place = Some(addr);
                self.f.stored = Some(a);
            }
        }
        let s = match &place {
            Some(a) => self.load(t, a),
            None => self.expr(slice),
        };
        let el = self.p.types.elem(t);
        let size = self.p.types.size_align(el).0;
        let late = self.f.dead.is_some(); // see liveness.rs: nothing may be left in spill slots
        let mut vals: Vec<_> = if late { vec![] } else { elems.iter().map(|a| self.expr(a)).collect() };
        let (mut src, mut extra) = (None, elems.len().to_string());
        if let Some(x) = spread {
            let v = self.expr(x);
            let (p, n) = self.parts(x.ty, &v);
            (src, extra) = (Some(p), n);
        }
        // Local to this function, so that LLVM keeps them in registers.
        let (ptr_slot, cap_slot) = (self.alloca_ll("ptr", 8), self.alloca_ll("i64", 8));
        self.f.private.extend([ptr_slot.clone(), cap_slot.clone()]);
        let (base, len, cap) = (self.extract(SLICE, &s, 0), self.extract(SLICE, &s, 1), self.extract(SLICE, &s, 2));
        self.emit(&format!("store ptr {base}, ptr {ptr_slot}"));
        self.emit(&format!("store i64 {cap}, ptr {cap_slot}"));
        let need = self.val(&format!("add nuw i64 {len}, {extra}"));
        let c = self.val(&format!("icmp ugt i64 {need}, {cap}"));
        let (grow, ok) = (self.new_label("grow"), self.new_label("ok"));
        self.cond_br(&c, &grow, &ok);
        self.label(&grow);
        let rt = self.rtype(el);
        // The first array can be in the frame: once, and for one append per slice.
        let room = MAX_FIRST / size.max(1);
        let first = match slice.kind {
            ExprKind::Var(v) => self.f.appended.insert(v),
            _ => true,
        };
        // A spread fits or not at run time (design/o3/14-spread-appends-in-frame.md); in functions that call runtime.GC, pointers in the
        // frame array would outlive their use.
        let fits = if spread.is_some() { room > 0 && !(late && self.p.types.has_pointers(el)) } else { room >= elems.len() as u64 };
        if matches!(mem, Storage::Stack | Storage::Caller(_)) && size > 0 && fits && first && place.is_none() {
            let used = self.alloca_ll("i8", 1);
            self.f.allocas.push_str(&format!("  store i8 0, ptr {used}\n"));
            let (stack, heap) = (self.new_label("stack"), self.new_label("heap"));
            let empty = self.val(&format!("icmp eq i64 {len}, 0"));
            let u = self.val(&format!("load i8, ptr {used}"));
            let unused = self.val(&format!("icmp eq i8 {u}, 0"));
            let mut c = self.val(&format!("and i1 {empty}, {unused}"));
            if spread.is_some() {
                let small = self.val(&format!("icmp ule i64 {extra}, {room}"));
                c = self.val(&format!("and i1 {c}, {small}"));
            }
            self.cond_br(&c, &stack, &heap);
            self.label(&stack);
            let array = self.p.types.mk(Kind::Array(room as i64, el));
            let p = self.object(array, mem);
            self.emit(&format!("store ptr {p}, ptr {ptr_slot}"));
            self.emit(&format!("store i64 {room}, ptr {cap_slot}"));
            self.emit(&format!("store i8 1, ptr {used}"));
            self.br(&ok);
            self.label(&heap);
        }
        let new = self.val(&format!("call {SLICE} @\"runtime.growslice\"(ptr nest null, ptr {base}, i64 {need}, i64 {cap}, i64 {extra}, ptr {rt}){}", self.effects(crate::Effects::Hidden)));
        let (p, c) = (self.extract(SLICE, &new, 0), self.extract(SLICE, &new, 2));
        self.emit(&format!("store ptr {p}, ptr {ptr_slot}"));
        self.emit(&format!("store i64 {c}, ptr {cap_slot}"));
        if let Some(a) = &place {
            // Only a new array needs the pointer and the capacity, and the pointer its barrier.
            self.store(Basic::UnsafePointer.ty(), &p, a);
            let at = self.offset(a, 16);
            self.emit(&format!("store i64 {c}, ptr {at}, align 8"));
        }
        self.label(&ok);
        if let Some(a) = &place {
            let at = self.offset(a, 8);
            self.emit(&format!("store i64 {need}, ptr {at}, align 8"));
        }
        let p = self.val(&format!("load ptr, ptr {ptr_slot}"));
        let off = self.val(&format!("mul nuw i64 {len}, {size}"));
        let to = self.val(&format!("getelementptr inbounds i8, ptr {p}, i64 {off}"));
        if let Some(src) = src.as_ref().filter(|_| self.p.types.has_pointers(el)) {
            self.typed_copy(el, &to, &extra, src, &extra);
        } else if let Some(src) = src {
            let n = self.val(&format!("mul i64 {extra}, {size}"));
            self.emit(&format!("call void @\"runtime.memmove\"(ptr nest null, ptr {to}, ptr {src}, i64 {n})"));
        }
        if late {
            vals = elems.iter().map(|a| self.expr(a)).collect();
        }
        for (i, v) in vals.iter().enumerate() {
            let a = self.offset(&to, i as u64 * size);
            self.store(el, v, &a);
        }
        let cap = self.val(&format!("load i64, ptr {cap_slot}"));
        let v = self.aggregate(SLICE, &[("ptr", &p), ("i64", &need), ("i64", &cap)]);
        self.set_dst(Some(dst), &v);
    }

    /// Oracle: walkSelectCases in cmd/compile/internal/walk/select.go.
    fn select(&mut self, cases: &[SelectCase], default: bool, chosen: VarId, ok: VarId) {
        let n = cases.len();
        let mut list = vec![];
        for c in cases {
            let ch = self.expr(&c.chan);
            let elem = match (&c.send, c.dst) {
                (Some(v), _) => {
                    let x = self.expr(v);
                    self.spill(v.ty, &x)
                }
                (None, Some(d)) => self.dst_addr(d),
                _ => "null".into(),
            };
            list.push((null(&ch).to_string(), elem));
        }
        let (index, received) = match (&list[..], default) {
            ([], false) => {
                self.emit("call void @\"runtime.block\"(ptr nest null)");
                ("-1".into(), None)
            }
            ([], true) => ("-1".into(), None),
            ([(c, v)], false) if cases[0].send.is_some() => {
                self.emit(&format!("call void @\"runtime.chansend1\"(ptr nest null, ptr {c}, ptr {v})"));
                ("0".into(), None)
            }
            ([(c, v)], false) => ("0".into(), Some(self.val(&format!("call i8 @\"runtime.chanrecv2\"(ptr nest null, ptr {c}, ptr {v})")))),
            ([(c, v)], true) => {
                let (done, received) = if cases[0].send.is_some() {
                    (self.val(&format!("call i8 @\"runtime.selectnbsend\"(ptr nest null, ptr {c}, ptr {v})")), None)
                } else {
                    let r = self.val(&format!("call {{i8, i8}} @\"runtime.selectnbrecv\"(ptr nest null, ptr {v}, ptr {c})"));
                    (self.extract("{i8, i8}", &r, 0), Some(self.extract("{i8, i8}", &r, 1)))
                };
                let done = self.val(&format!("zext i8 {done} to i64"));
                (self.val(&format!("sub i64 {done}, 1")), received)
            }
            _ => {
                // Sends come first.
                let (sends, recvs): (Vec<_>, Vec<_>) = (0..n).partition(|i| cases[*i].send.is_some());
                let order = [&sends[..], &recvs[..]].concat();
                let array = self.alloca_ll(&format!("[{n} x {{ptr, ptr}}]"), 8);
                let scratch = self.alloca_ll(&format!("[{} x i16]", 2 * n), 2);
                for (at, i) in order.iter().enumerate() {
                    for (o, v) in [(0, &list[*i].0), (8, &list[*i].1)] {
                        let a = self.offset(&array, 16 * at as u64 + o);
                        self.emit(&format!("store ptr {v}, ptr {a}"));
                    }
                }
                let r = self.val(&format!(
                    "call {{i64, i8}} @\"runtime.selectgo\"(ptr nest null, ptr {array}, ptr {scratch}, ptr null, i64 {}, i64 {}, i8 {})",
                    sends.len(), recvs.len(), !default as u8
                ));
                let mut index = self.extract("{i64, i8}", &r, 0);
                if order.iter().enumerate().any(|(at, i)| at != *i) {
                    // Back to the order of the source.
                    let at = index.clone();
                    index = "-1".into();
                    for (j, i) in order.iter().enumerate() {
                        let c = self.val(&format!("icmp eq i64 {at}, {j}"));
                        index = self.val(&format!("select i1 {c}, i64 {i}, i64 {index}"));
                    }
                }
                (index, Some(self.extract("{i64, i8}", &r, 1)))
            }
        };
        self.set_dst(Some(ok), &received.unwrap_or("0".into()));
        self.set_dst(Some(chosen), &index);
    }

    /// For s = s[:n] and s = s[:n:m] in memory: stores only the length, and the capacity if it is given. The pointer stays
    /// the same, so there is no barrier; the collector relies on this where it must not have one. Oracle: "We're
    /// assigning a slicing operation back to its source" in ssagen/ssa.go.
    fn store_resliced(&mut self, p: &Expr, e: &Expr, v: &str, a: &str) -> bool {
        let ExprKind::Slice(x, [low, _, max]) = &e.kind else { return false };
        let from_start = low.as_ref().is_none_or(|l| matches!(&l.kind, ExprKind::Zero) || matches!(&l.kind, ExprKind::Int(n) if *n == 0.into()));
        if !from_start || self.on_stack(a) || !same_place(p, x) {
            return false;
        }
        let fields: &[u64] = if max.is_some() { &[1, 2] } else { &[1] };
        let ll = self.llty(p.ty);
        for i in fields {
            let n = self.extract(&ll, v, *i as usize);
            let at = self.offset(a, i * 8);
            self.emit(&format!("store i64 {n}, ptr {at}, align 8"));
        }
        true
    }

    fn extend_slice(&mut self, dst: VarId, slice: &Expr, by: &Expr) {
        let t = slice.ty;
        let s = self.expr(slice);
        let n = self.int(by);
        let el = self.p.types.elem(t);
        let (size, rt) = (self.p.types.size_align(el).0, self.rtype(el));
        let (bad, good) = (self.new_label("bad"), self.new_label("good"));
        let c = self.val(&format!("icmp slt i64 {n}, 0"));
        self.cond_br(&c, &bad, &good);
        self.label(&bad);
        self.val(&format!("call ptr @\"runtime.makeslice\"(ptr nest null, ptr {rt}, i64 {n}, i64 {n})"));
        self.term("unreachable"); // it has panicked
        self.label(&good);
        let (base, len, cap) = (self.extract(SLICE, &s, 0), self.extract(SLICE, &s, 1), self.extract(SLICE, &s, 2));
        let need = self.val(&format!("add nuw i64 {len}, {n}"));
        let c = self.val(&format!("icmp ugt i64 {need}, {cap}"));
        let (grow, ok) = (self.new_label("grow"), self.new_label("ok"));
        let from = self.here();
        self.cond_br(&c, &grow, &ok);
        self.label(&grow);
        let new = self.val(&format!("call {SLICE} @\"runtime.growslice\"(ptr nest null, ptr {base}, i64 {need}, i64 {cap}, i64 {n}, ptr {rt}){}", self.effects(crate::Effects::Hidden)));
        let (p1, c1) = (self.extract(SLICE, &new, 0), self.extract(SLICE, &new, 2));
        self.label(&ok);
        let p = self.val(&format!("phi ptr [{base}, %{from}], [{p1}, %{grow}]"));
        let cap = self.val(&format!("phi i64 [{cap}, %{from}], [{c1}, %{grow}]"));
        let off = self.val(&format!("mul nuw i64 {len}, {size}"));
        let to = self.val(&format!("getelementptr inbounds i8, ptr {p}, i64 {off}"));
        let bytes = self.val(&format!("mul nuw i64 {n}, {size}"));
        self.clear_elements(el, &to, &bytes);
        let v = self.aggregate(SLICE, &[("ptr", &p), ("i64", &need), ("i64", &cap)]);
        self.set_dst(Some(dst), &v);
    }

    fn print_text(&mut self, s: &[u8]) {
        let p = self.bytes(s);
        self.emit(&format!("call void @rt_print_string(ptr {p}, i64 {})", s.len()));
    }
    fn print(&mut self, v: &str, t: Ty) {
        // Values of the runtime's type `quoted` are printed quoted, as gc does (walkPrint).
        if self.p.types.name(t) == "runtime.quoted" {
            let (p, n) = self.parts(t, v);
            self.emit(&format!("call void @rt_print_quoted(ptr {p}, i64 {n})"));
            return;
        }
        let types = &self.p.types;
        match types.ukind(t) {
            Kind::Basic(Basic::Bool) => self.emit(&format!("call void @rt_print_bool(i8 zeroext {v})")),
            Kind::Basic(Basic::String) => {
                let (p, n) = self.parts(t, v);
                self.emit(&format!("call void @rt_print_string(ptr {p}, i64 {n})"));
            }
            Kind::Basic(Basic::Float32) => self.emit(&format!("call void @rt_print_float32(float {v})")),
            Kind::Basic(Basic::Float64) => self.emit(&format!("call void @rt_print_float(double {v})")),
            Kind::Basic(b @ (Basic::Complex64 | Basic::Complex128)) => {
                let (f, part) = if *b == Basic::Complex64 { ("rt_print_complex64", "float") } else { ("rt_print_complex", "double") };
                let (r, i) = self.parts(t, v);
                self.emit(&format!("call void @{f}({part} {r}, {part} {i})"));
            }
            Kind::Basic(b) if b.int_info().is_some() => {
                let hex = types.as_named(t).is_some_and(|n| n.pkg == "runtime" && n.name == "runtime.hex");
                let f = if hex { "hex" } else if types.is_unsigned(t) { "uint" } else { "int" };
                let v = self.extend(v, t);
                self.emit(&format!("call void @rt_print_{f}(i64 {v})"));
            }
            Kind::Slice(_) => {
                let (p, n) = self.parts(t, v);
                let c = self.extract(SLICE, v, 2);
                self.emit(&format!("call void @rt_print_slice(ptr {p}, i64 {n}, i64 {c})"));
            }
            Kind::Interface(_) => {
                let (a, b) = self.parts(t, v);
                self.emit(&format!("call void @rt_print_iface(ptr {a}, ptr {b})"));
            }
            _ => self.emit(&format!("call void @rt_print_ptr(ptr {})", null(v))),
        }
    }
}

/// Do two places denote the same memory, with no side effects in between? For assignments of slicing and appends to their source.
fn same_place(x: &Expr, y: &Expr) -> bool {
    x.ty == y.ty
        && match (&x.kind, &y.kind) {
            (ExprKind::Var(a), ExprKind::Var(b)) => a == b,
            (ExprKind::Global(a), ExprKind::Global(b)) => a == b,
            (ExprKind::Int(a), ExprKind::Int(b)) => a == b,
            (ExprKind::Field(a, i), ExprKind::Field(b, j)) => i == j && same_place(a, b),
            (ExprKind::Deref(a), ExprKind::Deref(b)) => same_place(a, b),
            (ExprKind::Index(a, i), ExprKind::Index(b, j)) => same_place(a, b) && same_place(i, j),
            _ => false,
        }
}
