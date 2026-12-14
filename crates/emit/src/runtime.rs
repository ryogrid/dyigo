//! Declarations of the runtime functions called by generated code.

/// The calling convention of Go functions: as in C, but up to four integers are returned in registers.
/// C code can call them if they return less.
pub const CC: &str = "swiftcc";

/// "split-stack" makes LLVM compare the stack pointer, less the size of larger frames, with the
/// word at fs:0x70 before anything else, and call `__morestack` (crates/rt/src/asm.rs) if it is
/// below. Probes of the stack would write to the stacks of other goroutines.
pub const ATTRS: &str = "nounwind \"frame-pointer\"=\"all\" \"split-stack\" \"disable-tail-calls\"=\"true\"";

/// Makes the pass place-safepoints insert `POLL` in loops that have no calls and are not known to end
/// soon.
pub const GC: &str = "gc \"statepoint-example\"";

/// Is the stack guard poisoned? stackPreempt is larger than all addresses. The comparison and the
/// jump are one operation for the processor. `rt_poll` saves all registers.
pub const POLL: &str = r#"declare preserve_allcc void @rt_poll()
define weak_odr hidden void @gc.safepoint_poll() nounwind section ".text.go.poll" {
  %v = call i8 asm sideeffect "cmpq %fs:0x70, %rsp", "={@ccbe},~{dirflag},~{fpsr},~{flags}"()
  %c = icmp ne i8 %v, 0
  br i1 %c, label %preempt, label %done, !prof !{!"branch_weights", i32 1, i32 1000000}
preempt:
  call preserve_allcc void @rt_poll() cold
  br label %done
done:
  ret void
}
"#;

/// What these functions do with memory of the program: a collection changes nothing that the program
/// sees. Those that can panic at least read it, since deferred functions may look at everything.
pub const RUNTIME: &str = r#"
@rt_zerobase = external global i64
@rt_small_ints = external constant [256 x i64]
declare nonnull ptr @rt_conv16(i16 zeroext) memory(inaccessiblemem: readwrite) willreturn nounwind
declare nonnull ptr @rt_conv32(i32) memory(inaccessiblemem: readwrite) willreturn nounwind
declare nonnull ptr @rt_conv64(i64) memory(inaccessiblemem: readwrite) willreturn nounwind
declare nonnull ptr @rt_conv_string(ptr, i64) memory(inaccessiblemem: readwrite) willreturn nounwind
declare nonnull ptr @rt_conv_slice(ptr, i64, i64) memory(inaccessiblemem: readwrite) willreturn nounwind
declare void @rt_start(ptr, i32, ptr) noreturn
declare noalias nonnull ptr @rt_alloc(i64, i8 zeroext) allocsize(0) memory(inaccessiblemem: readwrite) willreturn nounwind
declare i8 @rt_eq(ptr, ptr, ptr) memory(read) nounwind
declare i8 @rt_iface_eq(ptr, ptr, ptr, ptr) memory(read) nounwind
declare void @rt_go(ptr)
declare void @rt_frame_push(ptr)
declare i32 @rt_checkpoint(ptr) returns_twice
declare void @rt_defer(ptr, ptr, i8 zeroext)
declare void @rt_defer_in(ptr, ptr, ptr, i8 zeroext)
declare void @rt_defer_return(ptr)
declare void @rt_defer_callee(ptr)
declare void @rt_defer_forward(ptr, ptr)
declare ptr @rt_recover_token(ptr)
declare {ptr, ptr} @rt_recover(ptr)
declare void @rt_print_int(i64)
declare void @rt_print_uint(i64)
declare void @rt_print_float(double)
declare void @rt_print_float32(float)
declare void @rt_print_complex(double, double)
declare void @rt_print_complex64(float, float)
declare void @rt_print_bool(i8 zeroext)
declare void @rt_print_string(ptr, i64)
declare void @rt_print_ptr(ptr)
declare void @rt_print_hex(i64)
declare void @rt_print_lock()
declare void @rt_print_unlock()
declare void @rt_print_iface(ptr, ptr)
declare void @rt_print_slice(ptr, i64, i64)
declare {ptr, i64} @rt_concat(ptr, ptr, i64, ptr, i64)
declare {ptr, i64} @rt_concat_n(ptr, ptr, i64)
declare i32 @rt_strcmp(ptr nocapture, i64, ptr nocapture, i64) memory(argmem: read) willreturn nounwind
declare i32 @memcmp(ptr nocapture, ptr nocapture, i64) memory(argmem: read) willreturn nounwind
declare {double, double} @rt_complex_div(double, double, double, double)
declare i64 @rt_decode_rune(ptr nocapture, i64, i64) memory(argmem: read) willreturn nounwind
declare {ptr, i64} @rt_rune_to_string(ptr, i64)
declare {ptr, i64} @rt_bytes_to_string(ptr, ptr, i64)
declare {ptr, i64} @rt_runes_to_string(ptr, ptr, i64)
declare void @rt_string_to_bytes(ptr, ptr, ptr, i64)
declare void @rt_string_to_runes(ptr, ptr, ptr, i64)
declare void @rt_makeslice(ptr, ptr, i64, i64)
declare {ptr, i64} @rt_growslice(ptr, i64, i64, ptr, i64) memory(read, inaccessiblemem: readwrite) nounwind
declare i64 @rt_copy(ptr, i64, ptr, i64, i64)
declare void @rt_entersyscall()
declare preserve_allcc void @rt_clear_stack()
declare void @rt_entersyscallblock()
declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1 immarg)
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1 immarg)
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1 immarg)
declare void @llvm.lifetime.start.p0(i64 immarg, ptr nocapture)
declare void @llvm.lifetime.end.p0(i64 immarg, ptr nocapture)
declare i64 @llvm.x86.sse2.cvttsd2si64(<2 x double>)
declare i32 @llvm.x86.sse2.cvttsd2si(<2 x double>)
declare double @llvm.sqrt.f64(double)
declare double @llvm.fabs.f64(double)
declare double @llvm.floor.f64(double)
declare double @llvm.ceil.f64(double)
declare double @llvm.trunc.f64(double)
declare double @llvm.roundeven.f64(double)
declare double @llvm.fma.f64(double, double, double)
declare double @llvm.arithmetic.fence.f64(double)
declare float @llvm.arithmetic.fence.f32(float)
declare i64 @llvm.ctpop.i64(i64)
declare i32 @llvm.ctpop.i32(i32)
declare i16 @llvm.ctpop.i16(i16)
declare i8 @llvm.ctpop.i8(i8)
declare {i64, i1} @llvm.uadd.with.overflow.i64(i64, i64)
declare {i64, i1} @llvm.usub.with.overflow.i64(i64, i64)
declare {i64, i1} @llvm.umul.with.overflow.i64(i64, i64)
declare double @llvm.copysign.f64(double, double)
declare i64 @llvm.ctlz.i64(i64, i1 immarg)
declare i32 @llvm.ctlz.i32(i32, i1 immarg)
declare i64 @llvm.cttz.i64(i64, i1 immarg)
declare i32 @llvm.cttz.i32(i32, i1 immarg)
declare i64 @llvm.bswap.i64(i64)
declare i32 @llvm.bswap.i32(i32)
declare i16 @llvm.bswap.i16(i16)
declare ptr @llvm.returnaddress(i32 immarg)
declare ptr @llvm.frameaddress.p0(i32 immarg)
declare float @llvm.maximum.f32(float, float)
declare float @llvm.minimum.f32(float, float)
declare double @llvm.maximum.f64(double, double)
declare double @llvm.minimum.f64(double, double)
"#;

/// Closures of type descriptors call these with the type in the second word.
pub const TYPE_EQUAL: (&str, &str) = (
    "define hidden swiftcc i8 @rt_type_equal(ptr nest %c, ptr %p, ptr %q) nounwind {\n  %a = getelementptr i8, ptr %c, i64 8\n  \
     %t = load ptr, ptr %a\n  %r = call i8 @rt_eq(ptr %t, ptr %p, ptr %q)\n  ret i8 %r\n}\n",
    "declare hidden swiftcc i8 @rt_type_equal(ptr nest, ptr, ptr)\n",
);
pub const TYPE_HASH: (&str, &str) = (
    "define hidden swiftcc i64 @rt_type_hash(ptr nest %c, ptr %p, i64 %h) nounwind {\n  %a = getelementptr i8, ptr %c, i64 8\n  \
     %t = load ptr, ptr %a\n  %r = call swiftcc i64 @\"runtime.typehash\"(ptr nest null, ptr %t, ptr %p, i64 %h)\n  ret i64 %r\n}\n",
    "declare hidden swiftcc i64 @rt_type_hash(ptr nest, ptr, i64)\n",
);
