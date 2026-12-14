//! Declarations of the runtime functions called by generated code.

pub const ATTRS: &str =
    "nounwind \"frame-pointer\"=\"all\" \"probe-stack\"=\"inline-asm\" \"disable-tail-calls\"=\"true\"";

pub const RUNTIME: &str = r#"
@rt_zerobase = external global i64
@rt_small_ints = external constant [256 x i64]
declare ptr @rt_conv16(i16 zeroext)
declare ptr @rt_conv32(i32)
declare ptr @rt_conv64(i64)
declare ptr @rt_conv_string(ptr, i64)
declare ptr @rt_conv_slice(ptr, i64, i64)
declare void @rt_start(ptr, i32, ptr) noreturn
declare noalias nonnull ptr @rt_alloc(i64, i8 zeroext)
declare i8 @rt_eq(ptr, ptr, ptr)
declare i8 @rt_iface_eq(ptr, ptr, ptr, ptr)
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
declare i32 @rt_strcmp(ptr, i64, ptr, i64)
declare i32 @memcmp(ptr, ptr, i64)
declare {double, double} @rt_complex_div(double, double, double, double)
declare i64 @rt_decode_rune(ptr, i64, i64)
declare {ptr, i64} @rt_rune_to_string(ptr, i64)
declare {ptr, i64} @rt_bytes_to_string(ptr, ptr, i64)
declare {ptr, i64} @rt_runes_to_string(ptr, ptr, i64)
declare void @rt_string_to_bytes(ptr, ptr, ptr, i64)
declare void @rt_string_to_runes(ptr, ptr, ptr, i64)
declare void @rt_makeslice(ptr, ptr, i64, i64)
declare {ptr, i64} @rt_growslice(ptr, i64, i64, ptr, i64)
declare i64 @rt_copy(ptr, i64, ptr, i64, i64)
declare ptr @rt_makechan(ptr, i64)
declare i64 @rt_select(ptr, i64, i8 zeroext, ptr)
declare void @rt_send(ptr, ptr)
declare i8 @rt_recv(ptr, ptr)
declare void @rt_close(ptr)
declare i64 @rt_chanlen(ptr)
declare i64 @rt_chancap(ptr)
declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1 immarg)
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1 immarg)
declare i64 @llvm.x86.sse2.cvttsd2si64(<2 x double>)
declare i32 @llvm.x86.sse2.cvttsd2si(<2 x double>)
declare double @llvm.sqrt.f64(double)
declare double @llvm.fabs.f64(double)
declare double @llvm.copysign.f64(double, double)
declare i64 @llvm.ctlz.i64(i64, i1 immarg)
declare i32 @llvm.ctlz.i32(i32, i1 immarg)
declare i64 @llvm.cttz.i64(i64, i1 immarg)
declare i32 @llvm.cttz.i32(i32, i1 immarg)
declare i64 @llvm.bswap.i64(i64)
declare i32 @llvm.bswap.i32(i32)
declare ptr @llvm.returnaddress(i32 immarg)
declare ptr @llvm.frameaddress.p0(i32 immarg)
declare float @llvm.maximum.f32(float, float)
declare float @llvm.minimum.f32(float, float)
declare double @llvm.maximum.f64(double, double)
declare double @llvm.minimum.f64(double, double)
"#;

/// Closures of type descriptors call these with the type in the second word.
pub const TYPE_EQUAL: (&str, &str) = (
    "define hidden i8 @rt_type_equal(ptr nest %c, ptr %p, ptr %q) nounwind {\n  %a = getelementptr i8, ptr %c, i64 8\n  \
     %t = load ptr, ptr %a\n  %r = call i8 @rt_eq(ptr %t, ptr %p, ptr %q)\n  ret i8 %r\n}\n",
    "declare hidden i8 @rt_type_equal(ptr nest, ptr, ptr)\n",
);
pub const TYPE_HASH: (&str, &str) = (
    "define hidden i64 @rt_type_hash(ptr nest %c, ptr %p, i64 %h) nounwind {\n  %a = getelementptr i8, ptr %c, i64 8\n  \
     %t = load ptr, ptr %a\n  %r = call i64 @\"runtime.typehash\"(ptr nest null, ptr %t, ptr %p, i64 %h)\n  ret i64 %r\n}\n",
    "declare hidden i64 @rt_type_hash(ptr nest, ptr, i64)\n",
);
