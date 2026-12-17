//! Symbols: `//go:linkname`, functions without body, and what the rest of the
//! compiler and the runtime need from Go code.

use crate::{Lower, Package};
use dyigo_syntax::ast::Decl;
use dyigo_syntax::Pos;
use dyigo_tir::FuncId;
use dyigo_types2::ObjId;
use dyigo_syntax::hash::{HashMap, HashSet};

/// Go functions called by generated code.
const CALLED: &[&str] = &[
    "rt_panic_nil", "rt_panic_divide", "rt_panic_shift", "rt_panic_index", "rt_panic_slice", "rt_panic_to_array",
    "rt_panic_assert", "rt_panic_range_state", "rt_unsafe_slice_check", "runtime.mapaccess1", "runtime.mapaccess2", "runtime.mapassign",
    "runtime.mapaccess1_fast32", "runtime.mapaccess2_fast32", "runtime.mapassign_fast32", "runtime.mapdelete_fast32",
    "runtime.mapaccess1_fast64", "runtime.mapaccess2_fast64", "runtime.mapassign_fast64", "runtime.mapassign_fast64ptr", "runtime.mapdelete_fast64",
    "runtime.mapaccess1_faststr", "runtime.mapaccess2_faststr", "runtime.mapassign_faststr", "runtime.mapdelete_faststr",
    "runtime.mapdelete", "runtime.mapclear", "runtime.makemap", "runtime.makemap_small", "runtime.rand", "runtime.rtMapIterInit", "runtime.mapIterNext",
    "runtime.rtItab", "runtime.rtPanicWrap", "runtime.gopanic", "runtime.typehash", "runtime.strhash", "runtime.memhash32", "runtime.memhash64", "runtime.interhash",
    "runtime.nilinterhash", "runtime.memhash", "runtime.f32hash", "runtime.f64hash", "runtime.c64hash", "runtime.c128hash", "runtime.makechan", "runtime.chansend1", "runtime.chanrecv1", "runtime.chanrecv2", "runtime.closechan",
    "runtime.chanlen", "runtime.chancap", "runtime.selectgo", "runtime.selectnbsend", "runtime.selectnbrecv", "runtime.block",
    "runtime.newobject", "runtime.mallocgcTinySC2",
    "runtime.mallocgcSmallScanNoHeaderSC1", "runtime.mallocgcSmallScanNoHeaderSC2", "runtime.mallocgcSmallScanNoHeaderSC3",
    "runtime.mallocgcSmallScanNoHeaderSC4", "runtime.mallocgcSmallScanNoHeaderSC5", "runtime.mallocgcSmallScanNoHeaderSC6",
    "runtime.mallocgcSmallScanNoHeaderSC7", "runtime.mallocgcSmallNoScanSC2", "runtime.mallocgcSmallNoScanSC3",
    "runtime.mallocgcSmallNoScanSC4", "runtime.mallocgcSmallNoScanSC5", "runtime.mallocgcSmallNoScanSC6", "runtime.mallocgcSmallNoScanSC7",
    "runtime.makeslice", "runtime.makeslicecopy", "runtime.typeAssert", "runtime.growslice", "runtime.typedslicecopy", "runtime.memclrHasPointers", "runtime.wbMove", "runtime.wbZero",
    "runtime.concatstring2", "runtime.concatstring3", "runtime.concatstring4", "runtime.concatstring5", "runtime.concatstrings",
    "runtime.convT16", "runtime.convT32", "runtime.convT64", "runtime.convTstring", "runtime.convTslice", "runtime.intstring",
    "runtime.slicebytetostring", "runtime.slicerunetostring", "runtime.stringtoslicebyte", "runtime.stringtoslicerune", "runtime.countrunes",
];
/// Go functions called by the runtime library, in the order of `Hooks` in crates/rt.
const HOOKS: &[&str] = &[
    "runtime.rtMain", "runtime.rtError", "runtime.rtFatalPanic", "runtime.rtSigpanic", "runtime.rtGoexit",
    "runtime.rtCheckTimers", "runtime.rtTakeTimers", "runtime.rtBubbleStatus", "runtime.rtBubbleActive", "runtime.cgocallbackg",
    "runtime.rtSchedinit", "runtime.rtMinit", "runtime.rtProcInit", "runtime.rtProcDestroy", "runtime.rtProcsResized", "runtime.rtAcquirep",
    "runtime.rtProcIdle", "runtime.rtFindGCWorker", "runtime.rtAssignGCWorker", "runtime.rtReleaseNextWorker", "runtime.rtShouldScheduleWorker", "runtime.rtNeedIdleWorker",
    "runtime.rtIdleWorker", "runtime.rtWakeFinalizers", "runtime.rtSysmon", "runtime.rtGoroutineEnds", "runtime.rtAddScannable",
    "runtime.rtTimeToRun", "runtime.wbBufFlush", "runtime.rtRecordUnlock", "runtime.rtStoreLockProfile",
];

/// Names that functions of overlay/runtime show in place of their own.
pub(crate) const RENAMED: &[(&str, &str)] =
    &[("runtime.rtMain", "runtime.main"), ("runtime.rtGoexit", "runtime.goexit"), ("runtime.rtSigpanic", "runtime.sigpanic")];

#[derive(Default)]
pub(crate) struct Links {
    /// Symbol given by a linkname directive, by local object.
    pub names: HashMap<ObjId, String>,
    /// Functions with a body, and variables that are not just references, by symbol.
    defs: HashMap<String, ObjId>,
    /// Functions implemented outside of Go, which several packages may declare.
    pub externals: HashMap<String, FuncId>,
    /// Symbols of C code that Go variables stand for (`//go:cgo_import_static`).
    pub foreign: HashSet<String>,
    /// Go functions called by C code (`//go:cgo_export_static`).
    pub exported: Vec<String>,
    /// Positions of functions with `//go:uintptrescapes` or `//go:uintptrkeepalive`.
    keep_alive: HashSet<Pos>,
    /// These functions, and those without a Go body.
    pub keeping: HashSet<FuncId>,
    /// Positions of functions with `//go:noinline`.
    pub noinline: HashSet<Pos>,
    /// Positions of functions with `//go:noescape`.
    pub noescape: HashSet<Pos>,
    /// Positions of functions with `//go:uintptrescapes`.
    pub uintptr_escapes: HashSet<Pos>,
    /// Positions of functions with `//go:cgo_unsafe_args`.
    pub c_frames: HashSet<Pos>,
    /// Positions of functions with `//go:nosplit` in the runtime.
    pub nosplit: HashSet<Pos>,
}

impl Lower<'_> {
    pub(crate) fn collect_links(&mut self, packages: &[Package]) {
        for p in packages {
            let scope = self.c.package(p.id).scope;
            let path = self.c.package(p.id).path.clone();
            let runtime = path == "runtime" || path == "syscall" || path.starts_with("internal/runtime/");
            for f in &p.files {
                for d in &f.pragmas {
                    match (d.text.split_whitespace().collect::<Vec<_>>()[..].as_ref(), d.owner) {
                        (["go:cgo_import_static", name], _) => drop(self.links.foreign.insert(name.to_string())),
                        // The entry point, which code generation makes.
                        (["go:cgo_export_static", "main"], _) => {}
                        (["go:cgo_export_static", name, ..], _) => self.links.exported.push(name.to_string()),
                        (["go:nosplit"], Some(f)) if runtime => drop(self.links.nosplit.insert(f)),
                        (["go:noinline"], Some(f)) => drop(self.links.noinline.insert(f)),
                        (["go:noescape"], Some(f)) => drop(self.links.noescape.insert(f)),
                        (["go:uintptrescapes"], Some(f)) => {
                            self.links.keep_alive.insert(f);
                            self.links.uintptr_escapes.insert(f);
                        }
                        (["go:uintptrkeepalive"], Some(f)) => drop(self.links.keep_alive.insert(f)),
                        (["go:cgo_unsafe_args"], Some(f)) => drop(self.links.c_frames.insert(f)),
                        _ => {}
                    }
                }
                for d in &f.directives {
                    let mut w = d.text.split_whitespace();
                    if !matches!(w.next(), Some("//go:linkname" | "//go:linknamestd")) {
                        continue;
                    }
                    if let (Some(local), Some(remote)) = (w.next(), w.next()) {
                        let o = self.c.scope_lookup(scope, local);
                        if o.is_some() {
                            self.links.names.insert(o, remote.to_string());
                        }
                    }
                }
            }
        }
        for p in packages {
            for d in p.files.iter().flat_map(|f| &f.decls) {
                let (names, defined) = match d {
                    Decl::Func(d) => (vec![d.name.pos], d.body.is_some()),
                    Decl::Var(v) => (v.names.iter().map(|n| n.pos).collect(), !v.values.is_empty()),
                    _ => continue,
                };
                for pos in names {
                    let Some(o) = self.c.info.defs.get(&pos).copied() else { continue };
                    let linked = self.links.names.contains_key(&o);
                    // A variable linked to another name refers to it, unless initialised.
                    if defined || (!linked && matches!(d, Decl::Var(_))) {
                        let s = self.link_symbol(o);
                        // An explicit link wins over the plain name.
                        if linked || !self.links.defs.contains_key(&s) {
                            self.links.defs.insert(s, o);
                        }
                        let own = self.symbol(o);
                        self.links.defs.entry(own).or_insert(o);
                    }
                }
            }
        }
    }

    /// Remembers whether `f`, which was declared as `o`, keeps pointers alive that are passed as
    /// uintptr.
    pub(crate) fn note_keeping(&mut self, o: ObjId, f: FuncId) {
        if self.decls.get(&o).is_some_and(|d| d.0.body.is_none() || self.links.keep_alive.contains(&d.0.pos)) {
            self.links.keeping.insert(f);
        }
    }
    /// The symbol of a function or variable, as its linkname directive says.
    pub(crate) fn link_symbol(&self, o: ObjId) -> String {
        self.links.names.get(&o).cloned().unwrap_or_else(|| self.symbol(o))
    }
    /// The object that defines what `o` only declares, or `o` itself.
    pub(crate) fn definition(&self, o: ObjId) -> ObjId {
        self.links.defs.get(&self.link_symbol(o)).copied().unwrap_or(o)
    }
    /// The definition of a function declared without body.
    pub(crate) fn bodyless(&self, o: ObjId) -> Option<ObjId> {
        self.links.defs.get(&self.link_symbol(o)).copied().filter(|d| *d != o)
    }

    /// A function of package runtime that code made here calls.
    pub(crate) fn runtime_function(&mut self, symbol: &str) -> Option<FuncId> {
        let o = self.links.defs.get(symbol).copied()?;
        Some(self.func_instance(o, vec![]))
    }

    pub(crate) fn runtime_functions(&mut self) {
        if !self.links.defs.contains_key(HOOKS[0]) {
            return; // without the runtime package: only for tests of the compiler
        }
        let mut get = |s: &&str| {
            let o = *self.links.defs.get(*s).unwrap_or_else(|| panic!("the runtime lacks {s}"));
            self.func_instance(o, vec![])
        };
        let mut called: Vec<_> = CALLED.iter().map(&mut get).collect();
        let exported = std::mem::take(&mut self.links.exported);
        for s in &exported {
            let o = *self.links.defs.get(s).unwrap_or_else(|| panic!("exported function {s} is not defined"));
            called.push(self.func_instance(o, vec![]));
        }
        self.p.called = called;
        let get = |s: &&str| self.func_instance(self.links.defs[*s], vec![]);
        self.p.hooks = HOOKS.iter().map(get).collect();
    }
}
