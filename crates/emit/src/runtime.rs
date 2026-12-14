//! Declarations of the runtime functions called by generated code.

pub const ATTRS: &str =
    "nounwind \"frame-pointer\"=\"all\" \"probe-stack\"=\"inline-asm\" \"disable-tail-calls\"=\"true\"";

pub const RUNTIME: &str = r#"
@rt_zerobase = external global i64
declare void @rt_start(ptr) noreturn
declare noalias nonnull ptr @rt_alloc(i64, i8 zeroext)
declare i8 @rt_eq(ptr, ptr, ptr)
declare i8 @rt_iface_eq(ptr, ptr, ptr, ptr)
declare ptr @rt_itab(ptr, ptr)
declare void @rt_panic_assert(ptr, ptr, ptr) cold noreturn
declare void @rt_go(ptr)
declare void @rt_frame_push(ptr)
declare i32 @rt_checkpoint(ptr) returns_twice
declare void @rt_defer(ptr, ptr, i8 zeroext)
declare void @rt_defer_return(ptr)
declare void @rt_defer_callee(ptr)
declare void @rt_defer_forward(ptr, ptr)
declare ptr @rt_recover_token(ptr)
declare {ptr, ptr} @rt_recover(ptr)
declare void @rt_panic(ptr, ptr) cold noreturn
declare void @rt_panic_nil() cold noreturn
declare void @rt_panic_divide() cold noreturn
declare void @rt_panic_shift() cold noreturn
declare void @rt_panic_index(i64, i64, i8 zeroext) cold noreturn
declare void @rt_panic_slice(i64, i64, i32) cold noreturn
declare void @rt_panic_to_array(i64, i64) cold noreturn
declare void @rt_print_int(i64)
declare void @rt_print_uint(i64)
declare void @rt_print_float(double)
declare void @rt_print_float32(float)
declare void @rt_print_complex(double, double)
declare void @rt_print_complex64(float, float)
declare void @rt_print_bool(i8 zeroext)
declare void @rt_print_string(ptr, i64)
declare void @rt_print_ptr(ptr)
declare void @rt_print_iface(ptr, ptr)
declare void @rt_print_slice(ptr, i64, i64)
declare {ptr, i64} @rt_concat(ptr, i64, ptr, i64)
declare {ptr, i64} @rt_concat_n(ptr, i64)
declare i32 @rt_strcmp(ptr, i64, ptr, i64)
declare i8 @rt_streq(ptr, ptr, i64)
declare {double, double} @rt_complex_div(double, double, double, double)
declare void @rt_panic_range_state(i64) cold noreturn
declare void @rt_unsafe_slice_check(ptr, i64, i64)
declare i64 @rt_decode_rune(ptr, i64, i64)
declare {ptr, i64} @rt_rune_to_string(i64)
declare {ptr, i64} @rt_bytes_to_string(ptr, i64)
declare {ptr, i64} @rt_runes_to_string(ptr, i64)
declare void @rt_string_to_bytes(ptr, ptr, i64)
declare void @rt_string_to_runes(ptr, ptr, i64)
declare void @rt_makeslice(ptr, ptr, i64, i64)
declare void @rt_growslice(ptr, ptr, i64)
declare i64 @rt_copy(ptr, i64, ptr, i64, i64)
declare ptr @rt_makemap(ptr, i64)
declare ptr @rt_mapget(ptr, ptr, ptr)
declare ptr @rt_mapassign(ptr, ptr, ptr)
declare void @rt_mapdelete(ptr, ptr, ptr)
declare void @rt_mapclear(ptr)
declare void @rt_mapiter(ptr, ptr)
declare i8 @rt_mapnext(ptr)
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
declare float @llvm.maximum.f32(float, float)
declare float @llvm.minimum.f32(float, float)
declare double @llvm.maximum.f64(double, double)
declare double @llvm.minimum.f64(double, double)
"#;

