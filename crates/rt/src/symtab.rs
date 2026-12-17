//! Functions, files and lines of code addresses, walking stacks, and tracebacks.
//! Oracle: symtab.go, symtabinl.go, traceback.go.
//!
//! Everything is read from the DWARF of the executable when it is first wanted
//! (design/03-codegen.md), and what was found is kept for ever. The memory is that
//! of Rust, so it must not hold pointers to Go objects.

use crate::asm::{getg, rt_gostart, systemstack};
use crate::proc::{self, readgstatus};
use crate::runtime2::*;
use crate::signal::{rt_sigpanic, rt_sigpanic_end};
use crate::types::{Pair, Str};
use addr2line::gimli::{self, EndianSlice, LittleEndian, SectionId, UnitOffset};
use std::collections::HashMap;
use std::fmt::Write;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard};

type Reader = EndianSlice<'static, LittleEndian>;

/// type funcInfo in overlay/runtime/symtab.go, which is behind *runtime.Func.
#[repr(C)]
pub struct Func {
    name: Str,
    file: Str,
    line: i64,
    start_line: i64,
    entry: usize,
    inlined: bool,
}

/// A call in the source: type frameInfo in overlay/runtime/symtab.go.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Frame {
    name: Str,
    file: Str,
    line: i64,
    start_line: i64,
    /// Of the function that the code belongs to after inlining.
    entry: usize,
    /// Null if inlined.
    func: *const Func,
    params: bool,
    wrapper: bool,
}

impl Frame {
    fn name(&self) -> &'static str {
        text(self.name)
    }
    /// Wrappers that call these are not left out (elideWrapperCalling).
    fn raises(&self) -> bool {
        matches!(self.name(), "runtime.gopanic" | "runtime.sigpanic" | "runtime.rtPanicWrap")
    }
}

fn text(s: Str) -> &'static str {
    // SAFETY: made by `str_of` from leaked memory.
    unsafe { std::str::from_utf8_unchecked(crate::bytes(s)) }
}
fn str_of(s: &'static str) -> Str {
    Str { ptr: s.as_ptr(), len: s.len() as i64 }
}

/// A return address as `runtime.Callers` sees it.
struct Return {
    pc: usize,
    trap: bool,
    frames: &'static [Frame],
    /// The addresses that stand for `frames`.
    pcs: &'static [usize],
}

struct Table {
    context: Option<addr2line::Context<Reader>>,
    frames: HashMap<usize, &'static [Frame]>,
    funcs: HashMap<usize, &'static Func>,
    strings: HashMap<String, Str>,
    returns: HashMap<(usize, bool), &'static Return>,
    /// Has the executable been read since the last `release`?
    read: bool,
}

/// The mapping of the executable (`sections`).
static MAPPED: (AtomicUsize, AtomicUsize) = (AtomicUsize::new(0), AtomicUsize::new(0));

impl Table {
    /// Gives the pages of the executable that were read back: what has been found is kept, and they would count as
    /// resident memory for ever (some megabytes, after the first sample of the memory profile). They stay in the page cache.
    fn release(&mut self) {
        if std::mem::take(&mut self.read) {
            // SAFETY: the pages are of a private mapping of the file that is only read; they are read again when used.
            unsafe { libc::madvise(MAPPED.0.load(Relaxed) as *mut libc::c_void, MAPPED.1.load(Relaxed), libc::MADV_DONTNEED) };
        }
    }
}
// SAFETY: the raw pointers are to leaked memory that is never written again.
unsafe impl Send for Table {}

static TABLE: Mutex<Option<Table>> = Mutex::new(None);

/// Where the addresses begin that stand for calls without code of their own.
const VIRTUAL: usize = 1 << 62;
const STRIDE: usize = 16;
const MAX_DEPTH: usize = 1 << 12;

/// An address that stands for the frames of the instruction at `pc` without the first `depth` ones. gc has
/// instructions for this that do nothing; here it is outside of the address space. Programs compare such
/// addresses between runs (internal/bisect), so they depend on nothing else.
fn virtual_pc(pc: usize, depth: usize) -> usize {
    // Users subtract 1 from return addresses.
    VIRTUAL + (pc * MAX_DEPTH + depth) * STRIDE + 1
}

/// The sections of the executable, which stays mapped.
unsafe fn sections() -> Option<gimli::Dwarf<Reader>> {
    let fd = libc::open(c"/proc/self/exe".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
    if fd < 0 {
        return None;
    }
    let mut st: libc::stat = std::mem::zeroed();
    libc::fstat(fd, &mut st);
    let map = libc::mmap(null_mut(), st.st_size as usize, libc::PROT_READ, libc::MAP_PRIVATE, fd, 0);
    libc::close(fd);
    if map == libc::MAP_FAILED {
        return None;
    }
    MAPPED.0.store(map as usize, Relaxed);
    MAPPED.1.store(st.st_size as usize, Relaxed);
    let file: &[u8] = std::slice::from_raw_parts(map.cast(), st.st_size as usize);
    let header = &*file.as_ptr().cast::<libc::Elf64_Ehdr>();
    let table = file.as_ptr().add(header.e_shoff as usize).cast::<libc::Elf64_Shdr>();
    let headers = std::slice::from_raw_parts(table, header.e_shnum as usize);
    let data = |h: &libc::Elf64_Shdr| file.get(h.sh_offset as usize..(h.sh_offset + h.sh_size) as usize).unwrap_or(&[]);
    let names = data(headers.get(header.e_shstrndx as usize)?);
    let find = |id: SectionId| -> Result<Reader, gimli::Error> {
        let is = |h: &&libc::Elf64_Shdr| names.get(h.sh_name as usize..).is_some_and(|n| n.split(|b| *b == 0).next() == Some(id.name().as_bytes()));
        Ok(EndianSlice::new(headers.iter().find(is).map_or(&[], data), LittleEndian))
    };
    let mut dwarf = gimli::Dwarf::load(find).ok()?;
    // The modules of the program come first. Those of this library are of no use.
    let mut units = dwarf.units();
    let mut end = 0;
    while let Ok(Some(h)) = units.next() {
        let abbrevs = dwarf.abbreviations(&h).ok()?;
        let mut entries = h.entries(&abbrevs);
        let root = entries.next_dfs().ok()??;
        if !matches!(root.attr_value(gimli::DW_AT_language), Some(gimli::AttributeValue::Language(gimli::DW_LANG_Go))) {
            break;
        }
        end = h.debug_info_offset()?.0 + h.length_including_self();
    }
    let info = find(SectionId::DebugInfo).ok()?.slice();
    dwarf.debug_info = gimli::DebugInfo::new(&info[..end], LittleEndian);
    // Covers everything, and is optional.
    dwarf.debug_aranges = gimli::DebugAranges::new(&[], LittleEndian);
    Some(dwarf)
}

/// Attributes of a function that may be inlined, from its abstract description.
fn declaration(unit: gimli::UnitRef<'_, Reader>, at: UnitOffset) -> Option<(i64, bool, Option<usize>)> {
    let e = unit.entry(at).ok()?;
    let entry = e.attr_value(gimli::DW_AT_low_pc).and_then(|v| unit.attr_address(v).ok()?).map(|a| a as usize);
    let e = match e.attr_value(gimli::DW_AT_abstract_origin) {
        Some(gimli::AttributeValue::UnitRef(o)) => unit.entry(o).ok()?,
        _ => e,
    };
    let line = e.attr_value(gimli::DW_AT_decl_line).and_then(|v| v.udata_value()).unwrap_or(0);
    let artificial = matches!(e.attr_value(gimli::DW_AT_artificial), Some(gimli::AttributeValue::Flag(true)));
    Some((line as i64, artificial, entry))
}

impl Table {
    fn string(&mut self, s: &str) -> Str {
        if let Some(s) = self.strings.get(s) {
            return *s;
        }
        let r = str_of(s.to_string().leak());
        self.strings.insert(s.into(), r);
        r
    }

    /// The calls that the instruction at `pc` is a part of, the innermost first.
    /// Empty outside of Go code.
    fn frames(&mut self, pc: usize) -> &'static [Frame] {
        if pc >= VIRTUAL {
            let n = (pc - VIRTUAL) / STRIDE;
            return self.frames(n / MAX_DEPTH).get(n % MAX_DEPTH..).unwrap_or(&[]);
        }
        if let Some(f) = self.frames.get(&pc) {
            return f;
        }
        let frames = self.find(pc).unwrap_or_default().leak();
        self.frames.insert(pc, frames);
        frames
    }
    fn find(&mut self, pc: usize) -> Option<Vec<Frame>> {
        // Not in the code of the executable: addresses of C code from SetCgoTraceback, for example. Units of the
        // debug information may begin at 0.
        extern "C" {
            static __executable_start: u8;
            static etext: u8;
        }
        if !(&raw const __executable_start as usize..&raw const etext as usize).contains(&pc) {
            return None;
        }
        let context = self.context.take()?;
        self.read = true;
        let mut out = vec![];
        let unit = context.find_dwarf_and_unit(pc as u64).skip_all_loads();
        if let (Some(unit), Ok(mut frames)) = (unit, context.find_frames(pc as u64).skip_all_loads()) {
            while let Ok(Some(f)) = frames.next() {
                let (Some(name), Some(at)) = (f.function, f.dw_die_offset) else { break };
                let (start_line, wrapper, entry) = declaration(unit, at).unwrap_or_default();
                let name = name.name.to_string_lossy();
                // See the end of Emit::func in crates/emit/src/lib.rs.
                let params = name.ends_with("(...)");
                let name = self.string(name.rsplit_once('(').map_or(&*name, |n| n.0));
                let at = f.location.as_ref();
                let file = at.and_then(|l| l.file).unwrap_or("??");
                // Names that are none have got the directory of the compilation unit.
                let place = file.rfind("/<autogenerated>").or(file.rfind("/??"));
                let file = self.string(place.map_or(file, |i| &file[i + 1..]));
                // The call of __morestack belongs to no line.
                let line = at.and_then(|l| l.line).filter(|l| *l != 0).map_or(start_line, |l| l as i64);
                out.push(Frame { name, file, line, start_line, entry: entry.unwrap_or(0), func: null(), params, wrapper });
            }
        }
        self.context = Some(context);
        let last = *out.last()?;
        for f in &mut out {
            f.entry = last.entry;
        }
        let func = self.funcs.entry(last.entry).or_insert_with(|| {
            Box::leak(Box::new(Func { name: last.name, file: last.file, line: 0, start_line: last.start_line, entry: last.entry, inlined: false }))
        });
        out.last_mut()?.func = *func;
        Some(out)
    }

    /// `pc` is a return address, or that of an instruction that trapped.
    fn returns(&mut self, pc: usize, trap: bool) -> &'static Return {
        if let Some(r) = self.returns.get(&(pc, trap)) {
            return r;
        }
        let call = if trap { pc } else { pc - 1 };
        let frames = self.frames(call);
        let mut pcs = vec![];
        for depth in 0..frames.len() {
            // Programs ask FuncForPC about return addresses. After calls that do not
            // return, and at the end of inlined code, something else is there.
            let after = self.frames(call + 1);
            let same = after.len() == frames.len() && after[0].entry == frames[0].entry && after[0].name.ptr == frames[0].name.ptr;
            pcs.push(if depth == 0 && same { call + 1 } else { virtual_pc(call, depth) });
        }
        let r: &'static Return = Box::leak(Box::new(Return { pc, trap, frames, pcs: pcs.leak() }));
        self.returns.insert((pc, trap), r);
        r
    }
}

fn table(guard: &mut MutexGuard<'static, Option<Table>>) -> &'static mut Table {
    let t = guard.get_or_insert_with(|| Table {
        context: unsafe { sections() }.and_then(|s| addr2line::Context::from_dwarf(s).ok()),
        frames: HashMap::new(), funcs: HashMap::new(), strings: HashMap::new(), returns: HashMap::new(), read: true,
    });
    // SAFETY: callers keep the guard while they use it.
    unsafe { &mut *(t as *mut Table) }
}

/// Recently used results of `Table::returns`, for access without a lock.
static RECENT: [AtomicPtr<Return>; 4096] = [const { AtomicPtr::new(null_mut()) }; 4096];

fn returns(pc: usize, trap: bool) -> &'static Return {
    let slot = &RECENT[(pc ^ pc >> 12) % RECENT.len()];
    let r = slot.load(Acquire);
    // SAFETY: entries are never freed.
    if let Some(r) = unsafe { r.as_ref() }.filter(|r| r.pc == pc && r.trap == trap) {
        return r;
    }
    let mut guard = TABLE.lock().unwrap();
    let t = table(&mut guard);
    let r = t.returns(pc, trap);
    t.release();
    slot.store(r as *const Return as *mut Return, Release);
    r
}

/// Frames of C code at `pc`, from the symbolizer of SetCgoTraceback; empty without one. Oracle: expandCgoFrames.
#[no_mangle]
pub unsafe extern "C" fn rt_cgo_frames(pc: usize) -> Pair {
    // The address and length of the frames, which are never freed.
    static CACHE: Mutex<Option<HashMap<usize, (usize, usize)>>> = Mutex::new(None);
    if let Some(&(p, n)) = CACHE.lock().unwrap().as_ref().and_then(|c| c.get(&pc)) {
        return Pair(p, n);
    }
    let mut found = vec![];
    let mut arg: crate::cgo::SymbolizerArg = std::mem::zeroed();
    arg.pc = pc;
    let text = |p: *const libc::c_char| if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() };
    while crate::cgo::symbolize(&mut arg, false) {
        found.push((text(arg.func), text(arg.file), arg.lineno as i64, arg.entry));
        if arg.more == 0 {
            break;
        }
    }
    if found.is_empty() {
        return Pair(0, 0);
    }
    arg.pc = 0;
    crate::cgo::symbolize(&mut arg, false);
    let frames: &'static [Frame] = {
        let mut guard = TABLE.lock().unwrap();
        let t = table(&mut guard);
        let v: Vec<Frame> = found
            .iter()
            .map(|(name, file, line, entry)| Frame {
                name: t.string(name), file: t.string(file), line: *line, start_line: 0, entry: *entry, func: null(), params: false,
                wrapper: false,
            })
            .collect();
        v.leak()
    };
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(pc, (frames.as_ptr() as usize, frames.len()));
    Pair(frames.as_ptr() as usize, frames.len())
}

/// The calls at an address, which may be one made by `runtime.Callers`.
#[no_mangle]
pub extern "C" fn rt_pc_frames(pc: usize) -> Pair {
    let mut guard = TABLE.lock().unwrap();
    let t = table(&mut guard);
    let f = t.frames(pc);
    t.release();
    Pair(f.as_ptr() as usize, f.len())
}

/// An address for a call around the one that the return address `pc` stands for.
#[no_mangle]
pub extern "C" fn rt_outer_pc(pc: usize, depth: usize) -> usize {
    if pc < VIRTUAL {
        let mut guard = TABLE.lock().unwrap();
        let t = table(&mut guard);
        let r = t.returns(pc, false).pcs[depth];
        t.release();
        return r;
    }
    pc + depth * STRIDE
}

// ---- stacks

#[derive(Clone, Copy)]
struct Physical {
    /// Return address, or that of an instruction that trapped or was interrupted.
    pc: usize,
    trap: bool,
    /// The frame pointer of the function that `pc` is in.
    fp: usize,
}

/// Calls `f` with the frames of a stack until it returns false, beginning with
/// the function that contains `pc` and has the frame pointer `fp`. All code of
/// generated functions and of this library keeps frame pointers. Functions of C have a stack of
/// their own, and are left out.
unsafe fn walk(g: *const G, mut pc: usize, mut trap: bool, mut fp: usize, mut f: impl FnMut(Physical) -> bool) {
    let sigpanic = rt_sigpanic as *const () as usize..rt_sigpanic_end as *const () as usize;
    let mut low = (*g).stack.lo;
    loop {
        if pc != 0 && !f(Physical { pc, trap, fp }) {
            return;
        }
        if fp <= low || fp >= crate::stack::top(g) - 16 || fp % 8 != 0 {
            return;
        }
        low = fp;
        trap = sigpanic.contains(&pc);
        pc = *(fp as *const usize).add(1);
        fp = *(fp as *const usize);
    }
}

/// The same for a goroutine that does not run.
unsafe fn walk_other(g: *const G, mut f: impl FnMut(Physical) -> bool) {
    if (*g).syscallsp != 0 {
        return walk(g, (*g).syscallpc, false, (*g).syscallbp, f);
    }
    let saved = (*g).sched.sp;
    if (*(saved as *const Saved)).pc == rt_gostart as *const () as usize + 1 {
        f(Physical { pc: (*g).startpc, trap: true, fp: 0 });
    } else {
        walk(g, 0, false, saved + SAVED_FP, f);
    }
}

std::arch::global_asm!(
    // These pass on the frame pointer of the calling Go function and an address in it.
    ".globl rt_callers", "rt_callers:", "mov rcx, rbp", "mov r8, [rsp]", "jmp {callers}",
    ".globl rt_traceback", "rt_traceback:", "mov r8, rbp", "mov r9, [rsp]", "jmp {traceback}",
    // The same for the `go` statement.
    ".globl rt_go", "rt_go:", "mov rsi, [rsp]", "jmp {go}",
    ".globl rt_go_system", "rt_go_system:", "mov rsi, [rsp]", "jmp {go_system}",
    callers = sym callers, traceback = sym traceback, go = sym proc::newproc, go_system = sym proc::newproc_system,
);

/// Fills `pcs` with the addresses of the callers after skipping `skip` of them;
/// the first is the function that calls rt_callers. Oracle: tracebackPCs.
unsafe extern "C" fn callers(skip: usize, pcs: *mut usize, max: usize, fp: usize, pc: usize) -> usize {
    let g = getg();
    collect_pcs(|f| walk(g, pc, false, fp, f), (*g).callback, skip, pcs, max)
}
/// For the handler of SIGPROF: the addresses of the frames of `g` from the interrupted `pc` and frame pointer `fp`, without
/// looking at the debug information. `f` returns false to stop.
pub unsafe fn walk_physical(g: *const G, pc: usize, fp: usize, f: &mut dyn FnMut(usize) -> bool) {
    walk(g, pc, true, fp, |p| f(p.pc));
}
/// The addresses that runtime.Callers gives for the physical frames `pcs` of a CPU profile, inlined calls included; the first
/// is the interrupted instruction if `trap`. Frames without Go code are left out. Returns how many were put into `out`.
pub unsafe fn expand_physical(pcs: &[usize], trap: bool, out: &mut [usize]) -> usize {
    let mut n = 0;
    let mut callee_raises = false;
    for (i, pc) in pcs.iter().enumerate() {
        let r = returns(*pc, trap && i == 0);
        for (f, pc) in r.frames.iter().zip(r.pcs) {
            let elided = f.wrapper && !callee_raises;
            callee_raises = f.raises();
            if !elided && n < out.len() {
                out[n] = *pc;
                n += 1;
            }
        }
    }
    n
}
/// `callback` is the innermost call from C to Go of the goroutine whose stack is walked, if the addresses of the C code
/// that made the calls are wanted (SetCgoTraceback).
unsafe fn collect_pcs(
    walk: impl FnOnce(&mut dyn FnMut(Physical) -> bool), mut callback: *const crate::cgo::Callback, mut skip: usize, pcs: *mut usize,
    max: usize,
) -> usize {
    let mut n = 0;
    let mut callee_raises = false;
    walk(&mut |p| {
        // Frames older than a callback: the C code that called back comes first.
        while !callback.is_null() && (callback as usize) < p.fp {
            let mut buf = [0usize; 32];
            let k = crate::cgo::traceback((*callback).ctxt, 0, &mut buf, false);
            for pc in &buf[..k] {
                if skip > 0 {
                    skip -= 1;
                } else if n < max {
                    *pcs.add(n) = *pc;
                    n += 1;
                }
            }
            callback = (*callback).outer;
        }
        let r = returns(p.pc, p.trap);
        for (f, pc) in r.frames.iter().zip(r.pcs) {
            let elided = f.wrapper && !callee_raises;
            callee_raises = f.raises();
            if elided {
                continue;
            }
            if skip > 0 {
                skip -= 1;
            } else if n < max {
                *pcs.add(n) = *pc;
                n += 1;
            }
        }
        n < max
    });
    n
}

/// Stacks and labels of all goroutines of the program, the current one first: `max` stacks of
/// `depth` addresses, which end with 0 if shorter. Returns the number of goroutines. Oracle:
/// goroutineProfileWithLabelsSync.
#[no_mangle]
pub unsafe extern "C" fn rt_goroutine_profile(pcs: *mut usize, depth: usize, labels: *mut *mut u8, max: usize) -> usize {
    let (me, mut n) = (getg(), 0);
    let mut add = |g: *mut G| {
        if n < max {
            let to = pcs.add(n * depth);
            let k = collect_pcs(|f| walk_other(g, f), std::ptr::null(), 0, to, depth);
            if k < depth {
                *to.add(k) = 0;
            }
            crate::gc::shade((*g).labels);
            *labels.add(n) = (*g).labels;
        }
        n += 1;
    };
    add(me);
    proc::for_each_g(|g| {
        if g != me && !(*g).system && !matches!(readgstatus(g), Gidle | Gdead | Gdeadextra) {
            add(g);
        }
    });
        n
}

// ---- tracebacks

/// Set by `rt_traceback_init`.
static mut SETTINGS: *const Settings = null();

/// type tracebackSettings in overlay/runtime/symtab.go.
#[repr(C)]
pub struct Settings {
    /// traceback_cache of runtime1.go.
    level: *const u32,
    /// debug.tracebacklabels
    labels: *const i32,
    /// waitReasonStrings and isIdleInSynctest
    reasons: *const Str,
    idle: *const bool,
    /// Offset of the number in type synctestBubble.
    bubble_id: usize,
    maxstacksize: *const usize,
}
#[no_mangle]
pub unsafe extern "C" fn rt_traceback_init(s: *const Settings, running_panic_defers: *const AtomicU32) {
    SETTINGS = s;
    crate::panic::RUNNING_PANIC_DEFERS = running_panic_defers;
}

// Modes of rt_traceback, besides the level in the low byte.
/// Also the other goroutines.
const ALL: usize = 0x100;
/// An error in the runtime: shows everything about the current goroutine.
const THROW: usize = 0x200;

/// Of the innermost and the outermost calls, this many are shown.
const SHOWN: usize = 50;

/// Where a traceback goes: a buffer, or standard error if that is null.
struct Out {
    text: String,
    buf: *mut u8,
    max: usize,
    n: usize,
}
impl Out {
    fn stderr() -> Out {
        Out { text: String::new(), buf: null_mut(), max: 0, n: 0 }
    }
    unsafe fn flush(&mut self) {
        if self.buf.is_null() {
            crate::write_stderr(self.text.as_bytes());
        } else {
            let k = self.text.len().min(self.max - self.n);
            std::ptr::copy_nonoverlapping(self.text.as_ptr(), self.buf.add(self.n), k);
            self.n += k;
        }
        self.text.clear();
    }
}

/// funcNameForPrint: type arguments are not shown.
fn print_name(out: &mut String, name: &str) {
    if name == "runtime.gopanic" {
        return out.push_str("panic");
    }
    let mut depth = 0;
    for c in name.chars() {
        depth -= (c == ']') as i32;
        if depth == 0 {
            out.push(c);
        }
        if c == '[' {
            if depth == 0 {
                out.push_str("...");
            }
            depth += 1;
        }
    }
}

/// Oracle: isExportedRuntime.
fn exported_runtime(name: &str) -> bool {
    let name = name.strip_prefix("runtime.").unwrap_or(name);
    let (recv, name) = name.rsplit_once('.').unwrap_or(("A", name));
    let recv = recv.strip_prefix("(*").and_then(|r| r.strip_suffix(')')).unwrap_or(recv);
    [recv, name].iter().all(|s| s.starts_with(|c: char| c.is_ascii_uppercase()))
}

/// Oracle: showfuncinfo.
fn show(f: &Frame, level: usize, first: bool, callee_raises: bool) -> bool {
    if level > 1 {
        return true;
    }
    if f.wrapper && !callee_raises {
        return false;
    }
    let name = f.name();
    // They say that the goroutine is running finalizers or cleanups.
    if matches!(name, "runtime.runFinalizers" | "runtime.runCleanups") {
        return true;
    }
    if name == "runtime.gopanic" && !first {
        return true;
    }
    name.contains('.') && (!name.starts_with("runtime.") || exported_runtime(name))
}

/// Prints the calls in `stack` after the first `skip`. Oracle: traceback1.
fn print_stack(out: &mut Out, stack: &[Physical], skip: usize, level: usize, throwing: bool) {
    let visit = |runtime: bool, f: &mut dyn FnMut(usize, &Physical, &Physical, &Frame)| {
        let (mut skip, mut n, mut callee_raises, mut callee) = (skip, 0, false, &stack[0]);
        for p in stack {
            for frame in returns(p.pc, p.trap).frames {
                if skip > 0 {
                    skip -= 1;
                } else if runtime || throwing || show(frame, level, n == 0, callee_raises) {
                    f(n, p, callee, frame);
                    n += 1;
                }
                callee_raises = frame.raises();
            }
            callee = p;
        }
        n
    };
    if stack.is_empty() {
        return;
    }
    let mut runtime = false;
    let mut total = visit(runtime, &mut |_, _, _, _| {});
    if total == 0 {
        // Better than nothing.
        runtime = true;
        total = visit(runtime, &mut |_, _, _, _| {});
    }
    visit(runtime, &mut |n, p, callee, f| {
        if total > 2 * SHOWN && (SHOWN..total - SHOWN).contains(&n) {
            if n == SHOWN {
                let _ = writeln!(out.text, "...{} frames elided...", total - 2 * SHOWN);
            }
            return;
        }
        print_name(&mut out.text, f.name());
        let _ = write!(out.text, "({})\n\t{}:{}", if f.params || f.func.is_null() { "..." } else { "" }, text(f.file), f.line);
        if !f.func.is_null() {
            if p.pc > f.entry {
                let _ = write!(out.text, " +{:#x}", p.pc - f.entry);
            }
            if throwing || level >= 2 {
                let _ = write!(out.text, " fp={:#x}", p.fp + 16);
                if !std::ptr::eq(p, callee) {
                    let _ = write!(out.text, " sp={:#x}", callee.fp + 16);
                }
                let _ = write!(out.text, " pc={:#x}", p.pc);
            }
        }
        out.text.push('\n');
    });
}

/// Oracle: goroutineheader.
unsafe fn print_header(out: &mut String, g: *const G, level: usize, throwing: bool) {
    let g = &*g;
    let status = readgstatus(g) & !Gscan;
    let _ = write!(out, "goroutine {}", g.goid);
    if level >= 2 || throwing && !g.m.is_null() && g as *const G == (*g.m).curg {
        let _ = write!(out, " gp={g:p}");
        let _ = if g.m.is_null() { write!(out, " m=nil") } else { write!(out, " m={} mp={:p}", (*g.m).id, g.m) };
    }
    let mut name = match status {
        Gidle => "idle",
        Grunnable => "runnable",
        Grunning => "running",
        Gsyscall => "syscall",
        Gwaiting => "waiting",
        _ => "???",
    };
    let mut durable = false;
    if status == Gwaiting && g.waitreason != 0 && !SETTINGS.is_null() {
        name = text(*(*SETTINGS).reasons.add(g.waitreason as usize));
        durable = !g.bubble.is_null() && *(*SETTINGS).idle.add(g.waitreason as usize) && !name.ends_with("(durable)");
    }
    let _ = write!(out, " [{name}{}", if durable { " (durable)" } else { "" });
    let since = if matches!(status, Gwaiting | Gsyscall) { g.waitsince } else { 0 };
    let minutes = if since != 0 { (crate::os::rt_nanotime() - since) / 60_000_000_000 } else { 0 };
    if minutes >= 1 {
        let _ = write!(out, ", {minutes} minutes");
    }
    if !g.lockedm.is_null() {
        out.push_str(", locked to thread");
    }
    if !g.bubble.is_null() && !SETTINGS.is_null() {
        let _ = write!(out, ", synctest bubble {}", *g.bubble.add((*SETTINGS).bubble_id).cast::<u64>());
    }
    out.push(']');
    if !SETTINGS.is_null() && *(*SETTINGS).labels == 1 {
        // type label.Set of internal/runtime/pprof/label: a sorted slice of pairs.
        let set = g.labels.cast::<crate::types::Slice>();
        if !set.is_null() && (*set).len > 0 {
            let list = std::slice::from_raw_parts((*set).ptr.cast::<[Str; 2]>(), (*set).len as usize);
            let quote = |s: Str| {
                let s = String::from_utf8_lossy(crate::bytes(s)).into_owned();
                let plain = s.chars().all(|c| c.is_ascii_alphanumeric() || "./_".contains(c));
                if plain { s } else { format!("{s:?}") }
            };
            let list: Vec<_> = list.iter().map(|[k, v]| format!("{}: {}", quote(*k), quote(*v))).collect();
            let _ = write!(out, " {{{}}}", list.join(", "));
        }
    }
    out.push_str(":\n");
}

unsafe fn print_creator(out: &mut String, g: *const G, level: usize) {
    if (*g).goid == 1 || (*g).gopc == 0 {
        return;
    }
    let pc = (*g).gopc;
    // gc does not inline functions with go statements.
    let Some(f) = returns(pc, false).frames.iter().find(|f| show(f, level, false, false)) else { return };
    out.push_str("created by ");
    print_name(out, f.name());
    let _ = writeln!(out, " in goroutine {}\n\t{}:{} +{:#x}", (*g).parent_goid, text(f.file), f.line, pc.wrapping_sub(f.entry));
}

/// Prints all goroutines but `me`, in the order in which their structures were made. The world is stopped, or the
/// program is ending: then some may still run. Oracle: tracebackothers.
unsafe fn print_others(out: &mut Out, me: *const G, level: usize) {
    let mut list = vec![];
    proc::for_each_g(|g| {
        let dead = matches!(readgstatus(g), Gidle | Gdead | Gdeadextra);
        if g as *const G != me && !dead && (!(*g).system || level >= 2) {
            list.push(g);
        }
    });
    for g in list {
        out.text.push('\n');
        print_header(&mut out.text, g, level, false);
        if readgstatus(g) & !Gscan == Grunning && (*g).syscallsp == 0 {
            out.text.push_str("\tgoroutine running on other thread; stack unavailable\n");
        } else {
            let mut stack = vec![];
            walk_other(g, |p| {
                stack.push(p);
                true
            });
            print_stack(out, &stack, 0, level, false);
        }
        print_creator(&mut out.text, g, level);
        out.flush();
    }
}

unsafe fn print_current(out: &mut Out, skip: usize, mode: usize, pc: usize, trap: bool, fp: usize) {
    let (g, level) = (getg(), mode & 0xff);
    print_header(&mut out.text, g, level, mode & THROW != 0);
    let mut stack = vec![];
    walk(g, pc, trap, fp, |p| {
        stack.push(p);
        true
    });
    print_stack(out, &stack, skip, level, mode & THROW != 0);
    print_creator(&mut out.text, g, level);
    out.flush();
}

/// Writes the stack of the current goroutine, without the first `skip` calls,
/// to `buf`, or to standard error if it is null. Returns the length.
unsafe extern "C" fn traceback(buf: *mut u8, max: usize, skip: usize, mode: usize, fp: usize, pc: usize) -> usize {
    let mut out = Out { text: String::new(), buf, max, n: 0 };
    print_current(&mut out, skip, mode, pc, false, fp);
    if mode & ALL != 0 {
        let me = getg();
        if crate::crashing() {
            proc::freezetheworld();
            systemstack(|| print_others(&mut out, me, mode & 0xff));
        } else {
            // The caller has stopped the world.
            print_others(&mut out, me, mode & 0xff);
        }
    }
    out.n
}

/// What debug.SetMaxStack has set.
pub unsafe fn maxstacksize() -> usize {
    // The variable is initialised after the program has started.
    if SETTINGS.is_null() || (*SETTINGS).maxstacksize.is_null() { 1_000_000_000 } else { *(*SETTINGS).maxstacksize }
}

unsafe fn die() -> ! {
    if !SETTINGS.is_null() && *(*SETTINGS).level & 1 != 0 {
        crate::os::rt_abort();
    }
    libc::_exit(2)
}
unsafe fn level() -> usize {
    if SETTINGS.is_null() { 0 } else { (*(*SETTINGS).level >> 2) as usize }
}

/// Reports an error for which no goroutine in particular is to blame. On g0.
pub unsafe fn fatal_all(msg: &str) -> ! {
    crate::first_fatal();
    crate::rt_crashing();
    crate::write_stderr(format!("fatal error: {msg}\n").as_bytes());
    if level() > 0 {
        print_others(&mut Out::stderr(), null(), level());
    }
    die()
}

/// Prints what g0 is doing.
unsafe fn print_runtime_stack(g0: *mut G, pc: usize, trap: bool, fp: usize) {
    let (mut out, mut stack) = (Out::stderr(), vec![]);
    out.text.push_str("\nruntime stack:\n");
    walk(g0, pc, trap, fp, |p| {
        stack.push(p);
        true
    });
    print_stack(&mut out, &stack, 0, 2, true);
    out.flush();
}

/// Reports an error of the current goroutine found by this library.
#[inline(never)]
pub unsafe fn fatal(msg: &str) -> ! {
    crate::first_fatal();
    crate::rt_crashing();
    crate::write_stderr(format!("fatal error: {msg}\n").as_bytes());
    if level() > 0 && !getg().is_null() {
        let fp: usize;
        std::arch::asm!("mov {}, rbp", out(reg) fp);
        crate::write_stderr(b"\n");
        if (*(*getg()).m).g0 == getg() {
            // The functions of this library are only shown if RUST_BACKTRACE is set.
            print_runtime_stack(getg(), 0, false, fp);
            if std::env::var_os("RUST_BACKTRACE").is_some() {
                crate::write_stderr(format!("{}\n", std::backtrace::Backtrace::force_capture()).as_bytes());
            }
        } else {
            print_current(&mut Out::stderr(), 0, level(), 0, false, fp);
        }
    }
    die()
}

/// Prints a goroutine that is in a system call or C.
pub unsafe fn trace_syscall(g: *mut G) {
    let (mut out, mut stack) = (Out::stderr(), vec![]);
    print_header(&mut out.text, g, level(), false);
    walk_other(g, |p| {
        stack.push(p);
        true
    });
    print_stack(&mut out, &stack, 0, level(), false);
    print_creator(&mut out.text, g, level());
    out.flush();
}

/// The same in a signal handler, for the code that was interrupted.
pub unsafe fn fatal_signal(msg: &str, context: *const libc::ucontext_t) -> ! {
    crate::rt_crashing();
    crate::write_stderr(format!("fatal error: {msg}\n").as_bytes());
    trace_signal(context)
}
/// Prints the traceback for a fatal signal and exits.
pub unsafe fn trace_signal(context: *const libc::ucontext_t) -> ! {
    let regs = &(*context).uc_mcontext.gregs;
    let pc = regs[libc::REG_RIP as usize] as usize;
    let g = getg();
    // Code of other libraries may hold the lock of malloc.
    if level() > 0 && (g.is_null() || crate::gc::is_static(pc) || g == (*(*g).m).g0 && !(*(*g).m).incgo) {
        let mut me = null_mut();
        if !g.is_null() && g == (*(*g).m).curg {
            me = g;
            crate::write_stderr(b"\n");
            print_current(&mut Out::stderr(), 0, 2, pc, true, regs[libc::REG_RBP as usize] as usize);
        } else if !g.is_null() && g == (*(*g).m).g0 {
            print_runtime_stack(g, pc, true, regs[libc::REG_RBP as usize] as usize);
        }
        // As for the oracle's signals that are not caused by the program (SIGQUIT).
        if me.is_null() || level() > 1 {
            proc::freezetheworld();
            print_others(&mut Out::stderr(), me, level());
        }
    }
    die()
}
