//! Allocation, and stores of pointers with write barriers (design/04-runtime.md).
//! Oracle: cmd/compile/internal/ssa/writebarrier.go, (*state).newObject in ssagen/ssa.go.
//!
//! A store of pointers to memory that is not in the frame of the function becomes
//!
//! ```text
//!     cmp dword ptr [rt_write_barrier], 0
//!     jne slow                              slow: remember the new pointer and the one to be overwritten
//!     store
//! ```
//!
//! Stores with nothing but computations between them share one test, as with gc.
//! The collector changes the flag only while the goroutine is stopped at a call or a poll. Polls are inserted
//! after the optimiser, which must not move the test away from the store: so it is inline
//! assembly, which also gives a comparison with memory.

use crate::{Emit, null};
use dyigo_tir::*;

/// Up to this size, objects have allocation functions of their own (specializedMallocMax).
const SPECIALIZED: u64 = 80;
const MAX_TINY: u64 = 16;
/// Values with more pointers are handled by runtime.wbMove.
const MAX_INLINE: usize = 4;

/// Where an address points to, as far as the barrier is concerned.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Dst {
    /// Anywhere.
    Memory,
    /// A new object that contains zeros.
    New,
}

/// Stores that wait for others to share the test with.
#[derive(Default)]
pub(crate) struct Stores {
    /// The slots, unless they are new and zero, and the new pointers.
    barriers: Vec<(Option<String>, String)>,
    /// The instructions.
    lines: Vec<String>,
}
impl Stores {
    pub(crate) fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

impl Emit {
    /// Remembers that `to` points into the same object as `from`.
    pub(crate) fn derive(&mut self, from: &str, to: &str) {
        if self.on_stack(from) {
            self.f.in_frame.insert(to.to_string());
            if self.f.private.contains(from) {
                self.f.private.insert(to.to_string());
            }
        }
    }
    /// Is the address in the frame of this function?
    pub(crate) fn on_stack(&self, p: &str) -> bool {
        p.starts_with("%a") || self.f.in_frame.contains(p)
    }

    // ---- allocation

    /// A descriptor for the allocator and the collector: abi.Type with nothing but size and pointers, so
    /// that types need no descriptor just because they are allocated.
    pub(crate) fn gc_type(&mut self, size: u64, ptr_bytes: u64, words: &[u64]) -> String {
        let mut bits = vec![0u8; (ptr_bytes as usize / 8).div_ceil(64) * 8];
        words.iter().for_each(|w| bits[*w as usize / 8] |= 1 << (w % 8));
        let name = format!("@gctype.{size}.{:032x}", crate::hash128(&bits));
        if !self.defined.contains(&name) {
            let mask = self.bytes(&bits);
            self.define(
                &name, "constant ",
                &format!("{{i64, i64, i32, i8, i8, i8, i8, ptr, ptr, i32, i32}} {{i64 {size}, i64 {ptr_bytes}, i32 0, i8 0, i8 8, i8 8, i8 25, ptr null, ptr {mask}, i32 0, i32 0}}"),
            );
        }
        name
    }
    fn alloc_type(&mut self, t: Ty) -> String {
        let ptr_bytes = self.ptr_bytes(t);
        if ptr_bytes / 8 > crate::rtype::MAX_MASK_WORDS {
            return self.rtype(t);
        }
        let mut words = vec![];
        self.pointer_words(t, 0, &mut words);
        let size = self.p.types.size_align(t).0;
        self.gc_type(size, ptr_bytes, &words)
    }
    /// Allocates a zeroed object of type `t` on the heap.
    pub(crate) fn new_object(&mut self, t: Ty) -> String {
        let size = self.p.types.size_align(t).0;
        if size == 0 {
            return "@rt_zerobase".into();
        }
        let (rt, pointers) = (self.alloc_type(t), self.p.types.has_pointers(t));
        self.allocate(size, &rt, pointers)
    }
    pub(crate) fn allocate(&mut self, size: u64, rt: &str, pointers: bool) -> String {
        let tiny = !pointers && size < MAX_TINY;
        // What LLVM may know of the new object (design/llvm-hints/01): its size, and its alignment, which for the tiny allocator
        // follows the low bits of the size and is 8 otherwise. Not more: objects with pointers above 512 bytes start after a
        // header of 8 bytes (mallocgcSmallScanHeader).
        let align = if tiny { (size & size.wrapping_neg()).min(8) } else { 8 };
        let r = format!("{} align {align} dereferenceable({size})", self.fresh_result());
        // Zeroed, and removable if unused: these allocators cannot panic. Not in the runtime's own packages, as for `effects`.
        let kind = if self.f.attributed { " allockind(\"alloc,zeroed\")" } else { "" };
        let e = self.effects(crate::Effects::Hidden);
        let f = match size {
            _ if size > SPECIALIZED => {
                return self.val(&format!("call {r} ptr @\"runtime.newobject\"(ptr nest null, ptr {rt}){kind}{e}"));
            }
            _ if tiny => "TinySC2".to_string(),
            _ => {
                let class = [8, 16, 24, 32, 48, 64, 80].iter().position(|c| size <= *c).unwrap() + 1;
                format!("Small{}SC{class}", if pointers { "ScanNoHeader" } else { "NoScan" })
            }
        };
        self.val(&format!("call {r} ptr @\"runtime.mallocgc{f}\"(ptr nest null, i64 {size}, ptr {rt}, i8 1){kind}{e}"))
    }

    // ---- stores

    pub(crate) fn store(&mut self, t: Ty, v: &str, p: &str) {
        self.store_to(t, v, p, Dst::Memory, false)
    }
    /// The first store to a place in a new object.
    pub(crate) fn store_new(&mut self, t: Ty, v: &str, p: &str) {
        self.store_to(t, v, p, Dst::New, false)
    }
    pub(crate) fn store_volatile(&mut self, t: Ty, v: &str, p: &str, volatile: bool) {
        self.store_to(t, v, p, Dst::Memory, volatile)
    }
    /// Every store of a value of a Go type goes through here.
    fn store_to(&mut self, t: Ty, v: &str, p: &str, dst: Dst, volatile: bool) {
        let (size, align) = self.p.types.size_align(t);
        if size == 0 {
            return;
        }
        let zero = v == "zeroinitializer" || v == "null" || v == "@go.zero";
        let stack = self.on_stack(p);
        // Literals point to static data only.
        let quiet = dst == Dst::New && (zero || v.starts_with("@lit."));
        let wait = self.p.types.has_pointers(t) && !stack && !quiet && self.barrier(t, v, p, dst, zero);
        if self.big(t) && v == "@go.zero" && !volatile && size <= 64 && align == 8 {
            // By words, which LLVM can keep apart when others are stored next.
            for off in (0..size).step_by(8) {
                let a = self.offset(p, off);
                self.emit(&format!("store i64 0, ptr {a}, align 8"));
            }
            return;
        }
        let text = if self.big(t) && v == "@go.zero" {
            format!("call void @llvm.memset.p0.i64(ptr align {align} {p}, i8 0, i64 {size}, i1 {volatile})")
        } else if self.big(t) {
            format!("call void @llvm.memcpy.p0.p0.i64(ptr align {align} {p}, ptr align {align} {v}, i64 {size}, i1 {volatile})")
        } else {
            format!("store {}{} {v}, ptr {p}, align {align}", if volatile { "volatile " } else { "" }, self.llty(t))
        };
        if wait || !self.f.pending.is_empty() && !stack && !self.big(t) {
            let line = self.line(&text);
            self.f.pending.lines.push(line);
        } else {
            self.emit(&text);
        }
    }
    /// Can the instruction come before stores that wait: is it a computation, or an access to a slot of the frame that they cannot
    /// concern?
    pub(crate) fn passes_stores(&self, s: &str) -> bool {
        const PURE: [&str; 20] = [
            "getelementptr ", "extractvalue ", "insertvalue ", "icmp ", "select ", "add ", "sub ", "mul ", "and ", "or ", "xor ", "shl ", "lshr ",
            "ashr ", "zext ", "sext ", "trunc ", "ptrtoint ", "inttoptr ", "bitcast ",
        ];
        let op = s.split_once(" = ").map_or(s, |x| x.1);
        let local = || {
            let address = op.rsplit_once("ptr ").map_or("", |x| x.1);
            self.f.private.contains(address.split(',').next().unwrap_or(""))
        };
        // They do not concern temporaries, either.
        op.starts_with("call void @llvm.lifetime.") || PURE.iter().any(|p| op.starts_with(p)) || (op.starts_with("load ") || op.starts_with("store ")) && local()
    }
    /// Emits the stores that wait.
    pub(crate) fn flush_stores(&mut self) {
        if self.f.pending.is_empty() {
            return;
        }
        let Stores { barriers, lines } = std::mem::take(&mut self.f.pending);
        if !barriers.is_empty() {
            let done = self.if_marking();
            for (slot, new) in barriers {
                self.plain(&match slot {
                    None => format!("call preserve_allcc void @rt_gcwb1(ptr {new}) cold memory(inaccessiblemem: readwrite)"),
                    Some(p) => format!("call preserve_allcc void @rt_gcwb2(ptr {p}, ptr {new}) cold memory(inaccessiblemem: readwrite, argmem: read)"),
                });
            }
            self.label(&done);
        }
        lines.iter().for_each(|l| self.f.body.push_str(l));
    }

    /// Emits an instruction without a position, which barriers do not need; there are very many of them.
    fn plain(&mut self, s: &str) {
        self.f.body.push_str("  ");
        self.f.body.push_str(s);
        self.f.body.push('\n');
    }
    fn plain_val(&mut self, s: &str) -> String {
        self.f.tmp += 1;
        let t = format!("%t{}", self.f.tmp);
        self.plain(&format!("{t} = {s}"));
        t
    }
    /// Branches to a new block if the collector is marking. Returns the label of the one after it.
    fn if_marking(&mut self) -> String {
        self.here();
        let (slow, done) = (self.new_label("wb"), self.new_label("nowb"));
        let c = self.plain_val("call i8 asm sideeffect \"cmpl $$0, rt_write_barrier\", \"={\\40ccne},~{dirflag},~{fpsr},~{flags}\"()");
        let c = self.plain_val(&format!("trunc i8 {c} to i1"));
        self.plain(&format!("br i1 {c}, label %{slow}, label %{done}, !prof !{}", crate::units::UNLIKELY));
        self.f.terminated = true;
        self.label(&slow);
        done
    }
    /// The barrier for a store. Returns whether that has to wait for `flush_stores`.
    fn barrier(&mut self, t: Ty, v: &str, p: &str, dst: Dst, zero: bool) -> bool {
        let mut words = vec![];
        if self.ptr_bytes(t) <= 64 * 8 {
            self.pointer_words(t, 0, &mut words);
        }
        if words.is_empty() || words.len() > MAX_INLINE || self.big(t) {
            let rt = self.alloc_type(t);
            let done = self.if_marking();
            if zero {
                self.emit(&format!("call void @\"runtime.wbZero\"(ptr nest null, ptr {rt}, ptr {p}) cold{}", self.effects(crate::Effects::Hidden)));
            } else {
                let v = self.spill(t, v);
                self.emit(&format!("call void @\"runtime.wbMove\"(ptr nest null, ptr {rt}, ptr {p}, ptr {v}) cold{}", self.effects(crate::Effects::Hidden)));
            }
            self.label(&done);
            return false;
        }
        // Static data is not of interest.
        let single = self.llty(t) == "ptr";
        if dst == Dst::New && single && v.starts_with('@') {
            return false;
        }
        if self.f.terminated {
            self.here();
        }
        let part = match self.p.types.ukind(t) {
            _ if zero || single => None,
            Kind::Basic(Basic::String) | Kind::Slice(_) => Some(0),
            Kind::Interface(_) => Some(1),
            _ => None,
        };
        let new = if zero {
            vec!["null".to_string(); words.len()]
        } else if single {
            vec![if v.starts_with('@') { "null" } else { null(v) }.to_string()]
        } else if let Some(i) = part {
            let ll = self.llty(t);
            vec![self.extract(&ll, v, i)]
        } else {
            let v = self.spill(t, v);
            let load = |w: &u64| {
                let a = self.offset(&v, w * 8);
                self.val(&format!("load ptr, ptr {a}, align 8"))
            };
            words.iter().map(load).collect()
        };
        for (w, new) in words.iter().zip(new) {
            let slot = (dst == Dst::Memory).then(|| self.offset(p, w * 8));
            self.f.pending.barriers.push((slot, new));
        }
        true
    }

    /// copy(dst, src) for elements with pointers. Returns their number.
    pub(crate) fn typed_copy(&mut self, el: Ty, dp: &str, dn: &str, sp: &str, sn: &str) -> String {
        let rt = self.alloc_type(el);
        self.val(&format!("call i64 @\"runtime.typedslicecopy\"(ptr nest null, ptr {rt}, ptr {dp}, i64 {dn}, ptr {sp}, i64 {sn}){}", self.effects(crate::Effects::Args)))
    }
    /// Clears elements of a slice.
    pub(crate) fn clear_elements(&mut self, el: Ty, p: &str, bytes: &str) {
        if self.p.types.has_pointers(el) {
            // If there are none, the address can be that behind the object.
            let (some, done) = (self.new_label("clear"), self.new_label("cleared"));
            let c = self.val(&format!("icmp ne i64 {bytes}, 0"));
            self.cond_br(&c, &some, &done);
            self.label(&some);
            self.emit(&format!("call void @\"runtime.memclrHasPointers\"(ptr nest null, ptr {p}, i64 {bytes}){}", self.effects(crate::Effects::Args)));
            self.label(&done);
        } else {
            self.emit(&format!("call void @llvm.memset.p0.i64(ptr {p}, i8 0, i64 {bytes}, i1 false)"));
        }
    }
}
