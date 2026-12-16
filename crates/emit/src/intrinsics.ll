; Functions that the library declares without body, or whose body the processor
; does better. Included in each module that uses them, and always inlined.

define i32 @"sync/atomic.LoadInt32"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i32, ptr %p seq_cst, align 4
  ret i32 %v
}

define void @"sync/atomic.StoreInt32"(ptr nest %c, ptr %p, i32 %v) {
  store atomic volatile i32 %v, ptr %p seq_cst, align 4
  ret void
}

define i32 @"sync/atomic.SwapInt32"(ptr nest %c, ptr %p, i32 %v) {
  %o = atomicrmw volatile xchg ptr %p, i32 %v seq_cst
  ret i32 %o
}

define i8 @"sync/atomic.CompareAndSwapInt32"(ptr nest %c, ptr %p, i32 %o, i32 %n) {
  %r = cmpxchg volatile ptr %p, i32 %o, i32 %n seq_cst seq_cst
  %k = extractvalue {i32, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i32 @"sync/atomic.AddInt32"(ptr nest %c, ptr %p, i32 %d) {
  %o = atomicrmw volatile add ptr %p, i32 %d seq_cst
  %v = add i32 %o, %d
  ret i32 %v
}

define i32 @"sync/atomic.AndInt32"(ptr nest %c, ptr %p, i32 %m) {
  %o = atomicrmw volatile and ptr %p, i32 %m seq_cst
  ret i32 %o
}

define i32 @"sync/atomic.OrInt32"(ptr nest %c, ptr %p, i32 %m) {
  %o = atomicrmw volatile or ptr %p, i32 %m seq_cst
  ret i32 %o
}

define i32 @"sync/atomic.LoadUint32"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i32, ptr %p seq_cst, align 4
  ret i32 %v
}

define void @"sync/atomic.StoreUint32"(ptr nest %c, ptr %p, i32 %v) {
  store atomic volatile i32 %v, ptr %p seq_cst, align 4
  ret void
}

define i32 @"sync/atomic.SwapUint32"(ptr nest %c, ptr %p, i32 %v) {
  %o = atomicrmw volatile xchg ptr %p, i32 %v seq_cst
  ret i32 %o
}

define i8 @"sync/atomic.CompareAndSwapUint32"(ptr nest %c, ptr %p, i32 %o, i32 %n) {
  %r = cmpxchg volatile ptr %p, i32 %o, i32 %n seq_cst seq_cst
  %k = extractvalue {i32, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i32 @"sync/atomic.AddUint32"(ptr nest %c, ptr %p, i32 %d) {
  %o = atomicrmw volatile add ptr %p, i32 %d seq_cst
  %v = add i32 %o, %d
  ret i32 %v
}

define i32 @"sync/atomic.AndUint32"(ptr nest %c, ptr %p, i32 %m) {
  %o = atomicrmw volatile and ptr %p, i32 %m seq_cst
  ret i32 %o
}

define i32 @"sync/atomic.OrUint32"(ptr nest %c, ptr %p, i32 %m) {
  %o = atomicrmw volatile or ptr %p, i32 %m seq_cst
  ret i32 %o
}

define i64 @"sync/atomic.LoadInt64"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define void @"sync/atomic.StoreInt64"(ptr nest %c, ptr %p, i64 %v) {
  store atomic volatile i64 %v, ptr %p seq_cst, align 8
  ret void
}

define i64 @"sync/atomic.SwapInt64"(ptr nest %c, ptr %p, i64 %v) {
  %o = atomicrmw volatile xchg ptr %p, i64 %v seq_cst
  ret i64 %o
}

define i8 @"sync/atomic.CompareAndSwapInt64"(ptr nest %c, ptr %p, i64 %o, i64 %n) {
  %r = cmpxchg volatile ptr %p, i64 %o, i64 %n seq_cst seq_cst
  %k = extractvalue {i64, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i64 @"sync/atomic.AddInt64"(ptr nest %c, ptr %p, i64 %d) {
  %o = atomicrmw volatile add ptr %p, i64 %d seq_cst
  %v = add i64 %o, %d
  ret i64 %v
}

define i64 @"sync/atomic.AndInt64"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile and ptr %p, i64 %m seq_cst
  ret i64 %o
}

define i64 @"sync/atomic.OrInt64"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile or ptr %p, i64 %m seq_cst
  ret i64 %o
}

define i64 @"sync/atomic.LoadUint64"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define void @"sync/atomic.StoreUint64"(ptr nest %c, ptr %p, i64 %v) {
  store atomic volatile i64 %v, ptr %p seq_cst, align 8
  ret void
}

define i64 @"sync/atomic.SwapUint64"(ptr nest %c, ptr %p, i64 %v) {
  %o = atomicrmw volatile xchg ptr %p, i64 %v seq_cst
  ret i64 %o
}

define i8 @"sync/atomic.CompareAndSwapUint64"(ptr nest %c, ptr %p, i64 %o, i64 %n) {
  %r = cmpxchg volatile ptr %p, i64 %o, i64 %n seq_cst seq_cst
  %k = extractvalue {i64, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i64 @"sync/atomic.AddUint64"(ptr nest %c, ptr %p, i64 %d) {
  %o = atomicrmw volatile add ptr %p, i64 %d seq_cst
  %v = add i64 %o, %d
  ret i64 %v
}

define i64 @"sync/atomic.AndUint64"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile and ptr %p, i64 %m seq_cst
  ret i64 %o
}

define i64 @"sync/atomic.OrUint64"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile or ptr %p, i64 %m seq_cst
  ret i64 %o
}

define i64 @"sync/atomic.LoadUintptr"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define void @"sync/atomic.StoreUintptr"(ptr nest %c, ptr %p, i64 %v) {
  store atomic volatile i64 %v, ptr %p seq_cst, align 8
  ret void
}

define i64 @"sync/atomic.SwapUintptr"(ptr nest %c, ptr %p, i64 %v) {
  %o = atomicrmw volatile xchg ptr %p, i64 %v seq_cst
  ret i64 %o
}

define i8 @"sync/atomic.CompareAndSwapUintptr"(ptr nest %c, ptr %p, i64 %o, i64 %n) {
  %r = cmpxchg volatile ptr %p, i64 %o, i64 %n seq_cst seq_cst
  %k = extractvalue {i64, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i64 @"sync/atomic.AddUintptr"(ptr nest %c, ptr %p, i64 %d) {
  %o = atomicrmw volatile add ptr %p, i64 %d seq_cst
  %v = add i64 %o, %d
  ret i64 %v
}

define i64 @"sync/atomic.AndUintptr"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile and ptr %p, i64 %m seq_cst
  ret i64 %o
}

define i64 @"sync/atomic.OrUintptr"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile or ptr %p, i64 %m seq_cst
  ret i64 %o
}

define ptr @"sync/atomic.LoadPointer"(ptr nest %c, ptr %p) {
  %v = load atomic volatile ptr, ptr %p seq_cst, align 8
  ret ptr %v
}

define i32 @"internal/runtime/atomic.Load"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i32, ptr %p seq_cst, align 4
  ret i32 %v
}

define i8 @"internal/runtime/atomic.Load8"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i8, ptr %p seq_cst, align 1
  ret i8 %v
}

define i64 @"internal/runtime/atomic.Load64"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define i32 @"internal/runtime/atomic.LoadAcq"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i32, ptr %p seq_cst, align 4
  ret i32 %v
}

define i64 @"internal/runtime/atomic.LoadAcq64"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define i64 @"internal/runtime/atomic.LoadAcquintptr"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define i64 @"internal/runtime/atomic.Loaduint"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define i64 @"internal/runtime/atomic.Loaduintptr"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define i32 @"internal/runtime/atomic.Loadint32"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i32, ptr %p seq_cst, align 4
  ret i32 %v
}

define i64 @"internal/runtime/atomic.Loadint64"(ptr nest %c, ptr %p) {
  %v = load atomic volatile i64, ptr %p seq_cst, align 8
  ret i64 %v
}

define ptr @"internal/runtime/atomic.Loadp"(ptr nest %c, ptr %p) {
  %v = load atomic volatile ptr, ptr %p seq_cst, align 8
  ret ptr %v
}

define void @"internal/runtime/atomic.Store"(ptr nest %c, ptr %p, i32 %v) {
  store atomic volatile i32 %v, ptr %p seq_cst, align 4
  ret void
}

define void @"internal/runtime/atomic.Store8"(ptr nest %c, ptr %p, i8 %v) {
  store atomic volatile i8 %v, ptr %p seq_cst, align 1
  ret void
}

define void @"internal/runtime/atomic.Store64"(ptr nest %c, ptr %p, i64 %v) {
  store atomic volatile i64 %v, ptr %p seq_cst, align 8
  ret void
}

define void @"internal/runtime/atomic.StoreRel"(ptr nest %c, ptr %p, i32 %v) {
  store atomic volatile i32 %v, ptr %p seq_cst, align 4
  ret void
}

define void @"internal/runtime/atomic.StoreRel64"(ptr nest %c, ptr %p, i64 %v) {
  store atomic volatile i64 %v, ptr %p seq_cst, align 8
  ret void
}

define void @"internal/runtime/atomic.StoreReluintptr"(ptr nest %c, ptr %p, i64 %v) {
  store atomic volatile i64 %v, ptr %p seq_cst, align 8
  ret void
}

define void @"internal/runtime/atomic.Storeuintptr"(ptr nest %c, ptr %p, i64 %v) {
  store atomic volatile i64 %v, ptr %p seq_cst, align 8
  ret void
}

define void @"internal/runtime/atomic.Storeint32"(ptr nest %c, ptr %p, i32 %v) {
  store atomic volatile i32 %v, ptr %p seq_cst, align 4
  ret void
}

define void @"internal/runtime/atomic.Storeint64"(ptr nest %c, ptr %p, i64 %v) {
  store atomic volatile i64 %v, ptr %p seq_cst, align 8
  ret void
}

define void @"internal/runtime/atomic.StorepNoWB"(ptr nest %c, ptr %p, ptr %v) {
  store atomic volatile ptr %v, ptr %p seq_cst, align 8
  ret void
}

define i32 @"internal/runtime/atomic.Xadd"(ptr nest %c, ptr %p, i32 %d) {
  %o = atomicrmw volatile add ptr %p, i32 %d seq_cst
  %v = add i32 %o, %d
  ret i32 %v
}

define i64 @"internal/runtime/atomic.Xadd64"(ptr nest %c, ptr %p, i64 %d) {
  %o = atomicrmw volatile add ptr %p, i64 %d seq_cst
  %v = add i64 %o, %d
  ret i64 %v
}

define i64 @"internal/runtime/atomic.Xadduintptr"(ptr nest %c, ptr %p, i64 %d) {
  %o = atomicrmw volatile add ptr %p, i64 %d seq_cst
  %v = add i64 %o, %d
  ret i64 %v
}

define i32 @"internal/runtime/atomic.Xaddint32"(ptr nest %c, ptr %p, i32 %d) {
  %o = atomicrmw volatile add ptr %p, i32 %d seq_cst
  %v = add i32 %o, %d
  ret i32 %v
}

define i64 @"internal/runtime/atomic.Xaddint64"(ptr nest %c, ptr %p, i64 %d) {
  %o = atomicrmw volatile add ptr %p, i64 %d seq_cst
  %v = add i64 %o, %d
  ret i64 %v
}

define i32 @"internal/runtime/atomic.Xchg"(ptr nest %c, ptr %p, i32 %v) {
  %o = atomicrmw volatile xchg ptr %p, i32 %v seq_cst
  ret i32 %o
}

define i8 @"internal/runtime/atomic.Xchg8"(ptr nest %c, ptr %p, i8 %v) {
  %o = atomicrmw volatile xchg ptr %p, i8 %v seq_cst
  ret i8 %o
}

define i64 @"internal/runtime/atomic.Xchg64"(ptr nest %c, ptr %p, i64 %v) {
  %o = atomicrmw volatile xchg ptr %p, i64 %v seq_cst
  ret i64 %o
}

define i64 @"internal/runtime/atomic.Xchguintptr"(ptr nest %c, ptr %p, i64 %v) {
  %o = atomicrmw volatile xchg ptr %p, i64 %v seq_cst
  ret i64 %o
}

define i32 @"internal/runtime/atomic.Xchgint32"(ptr nest %c, ptr %p, i32 %v) {
  %o = atomicrmw volatile xchg ptr %p, i32 %v seq_cst
  ret i32 %o
}

define i64 @"internal/runtime/atomic.Xchgint64"(ptr nest %c, ptr %p, i64 %v) {
  %o = atomicrmw volatile xchg ptr %p, i64 %v seq_cst
  ret i64 %o
}

define i8 @"internal/runtime/atomic.Cas"(ptr nest %c, ptr %p, i32 %o, i32 %n) {
  %r = cmpxchg volatile ptr %p, i32 %o, i32 %n seq_cst seq_cst
  %k = extractvalue {i32, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i8 @"internal/runtime/atomic.Cas64"(ptr nest %c, ptr %p, i64 %o, i64 %n) {
  %r = cmpxchg volatile ptr %p, i64 %o, i64 %n seq_cst seq_cst
  %k = extractvalue {i64, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i8 @"internal/runtime/atomic.CasRel"(ptr nest %c, ptr %p, i32 %o, i32 %n) {
  %r = cmpxchg volatile ptr %p, i32 %o, i32 %n seq_cst seq_cst
  %k = extractvalue {i32, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i8 @"internal/runtime/atomic.Casuintptr"(ptr nest %c, ptr %p, i64 %o, i64 %n) {
  %r = cmpxchg volatile ptr %p, i64 %o, i64 %n seq_cst seq_cst
  %k = extractvalue {i64, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i8 @"internal/runtime/atomic.Casint32"(ptr nest %c, ptr %p, i32 %o, i32 %n) {
  %r = cmpxchg volatile ptr %p, i32 %o, i32 %n seq_cst seq_cst
  %k = extractvalue {i32, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i8 @"internal/runtime/atomic.Casint64"(ptr nest %c, ptr %p, i64 %o, i64 %n) {
  %r = cmpxchg volatile ptr %p, i64 %o, i64 %n seq_cst seq_cst
  %k = extractvalue {i64, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define i8 @"internal/runtime/atomic.Casp1"(ptr nest %c, ptr %p, ptr %o, ptr %n) {
  %r = cmpxchg volatile ptr %p, ptr %o, ptr %n seq_cst seq_cst
  %k = extractvalue {ptr, i1} %r, 1
  %b = zext i1 %k to i8
  ret i8 %b
}

define void @"internal/runtime/atomic.And8"(ptr nest %c, ptr %p, i8 %m) {
  %o = atomicrmw volatile and ptr %p, i8 %m seq_cst
  ret void
}

define void @"internal/runtime/atomic.And"(ptr nest %c, ptr %p, i32 %m) {
  %o = atomicrmw volatile and ptr %p, i32 %m seq_cst
  ret void
}

define i32 @"internal/runtime/atomic.And32"(ptr nest %c, ptr %p, i32 %m) {
  %o = atomicrmw volatile and ptr %p, i32 %m seq_cst
  ret i32 %o
}

define i64 @"internal/runtime/atomic.And64"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile and ptr %p, i64 %m seq_cst
  ret i64 %o
}

define i64 @"internal/runtime/atomic.Anduintptr"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile and ptr %p, i64 %m seq_cst
  ret i64 %o
}

define void @"internal/runtime/atomic.Or8"(ptr nest %c, ptr %p, i8 %m) {
  %o = atomicrmw volatile or ptr %p, i8 %m seq_cst
  ret void
}

define void @"internal/runtime/atomic.Or"(ptr nest %c, ptr %p, i32 %m) {
  %o = atomicrmw volatile or ptr %p, i32 %m seq_cst
  ret void
}

define i32 @"internal/runtime/atomic.Or32"(ptr nest %c, ptr %p, i32 %m) {
  %o = atomicrmw volatile or ptr %p, i32 %m seq_cst
  ret i32 %o
}

define i64 @"internal/runtime/atomic.Or64"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile or ptr %p, i64 %m seq_cst
  ret i64 %o
}

define i64 @"internal/runtime/atomic.Oruintptr"(ptr nest %c, ptr %p, i64 %m) {
  %o = atomicrmw volatile or ptr %p, i64 %m seq_cst
  ret i64 %o
}

define double @"math.Sqrt"(ptr nest %c, double %x) {
  %r = call double @llvm.sqrt.f64(double %x)
  ret double %r
}

define double @"math.sqrt"(ptr nest %c, double %x) {
  %r = call double @llvm.sqrt.f64(double %x)
  ret double %r
}

define double @"math.Abs"(ptr nest %c, double %x) {
  %r = call double @llvm.fabs.f64(double %x)
  ret double %r
}

define double @"math.Copysign"(ptr nest %c, double %x, double %y) {
  %r = call double @llvm.copysign.f64(double %x, double %y)
  ret double %r
}

define i64 @"math/bits.LeadingZeros64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctlz.i64(i64 %x, i1 false)
  ret i64 %r
}

define i64 @"math/bits.LeadingZeros32"(ptr nest %c, i32 %x) {
  %r = call i32 @llvm.ctlz.i32(i32 %x, i1 false)
  %z = zext i32 %r to i64
  ret i64 %z
}

define i64 @"math/bits.LeadingZeros"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctlz.i64(i64 %x, i1 false)
  ret i64 %r
}

define i64 @"math/bits.TrailingZeros64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.cttz.i64(i64 %x, i1 false)
  ret i64 %r
}

define i64 @"math/bits.TrailingZeros32"(ptr nest %c, i32 %x) {
  %r = call i32 @llvm.cttz.i32(i32 %x, i1 false)
  %z = zext i32 %r to i64
  ret i64 %z
}

define i64 @"math/bits.TrailingZeros"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.cttz.i64(i64 %x, i1 false)
  ret i64 %r
}

define i64 @"math/bits.Len64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctlz.i64(i64 %x, i1 false)
  %n = sub i64 64, %r
  ret i64 %n
}

define i64 @"math/bits.Len32"(ptr nest %c, i32 %x) {
  %r = call i32 @llvm.ctlz.i32(i32 %x, i1 false)
  %n = sub i32 32, %r
  %z = zext i32 %n to i64
  ret i64 %z
}

define i64 @"math/bits.Len"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctlz.i64(i64 %x, i1 false)
  %n = sub i64 64, %r
  ret i64 %n
}

define {i64, i64} @"math/bits.Mul64"(ptr nest %c, i64 %x, i64 %y) {
  %a = zext i64 %x to i128
  %b = zext i64 %y to i128
  %m = mul i128 %a, %b
  %h = lshr i128 %m, 64
  %hi = trunc i128 %h to i64
  %lo = trunc i128 %m to i64
  %r = insertvalue {i64, i64} poison, i64 %hi, 0
  %s = insertvalue {i64, i64} %r, i64 %lo, 1
  ret {i64, i64} %s
}

define i64 @"math/bits.ReverseBytes64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.bswap.i64(i64 %x)
  ret i64 %r
}

define i32 @"math/bits.ReverseBytes32"(ptr nest %c, i32 %x) {
  %r = call i32 @llvm.bswap.i32(i32 %x)
  ret i32 %r
}

define i8 @"crypto/internal/constanttime.boolToUint8"(ptr nest %c, i1 %b) {
  %r = zext i1 %b to i8
  ret i8 %r
}
define i64 @"internal/runtime/sys.GetCallerPC"(ptr nest %c) {
  %r = call ptr @llvm.returnaddress(i32 0)
  %i = ptrtoint ptr %r to i64
  ret i64 %i
}

define void @"internal/runtime/sys.Prefetch"(ptr nest %c, i64 %p) {
  %q = inttoptr i64 %p to ptr
  call void @llvm.prefetch.p0(ptr %q, i32 0, i32 3, i32 1)
  ret void
}

define void @"internal/runtime/sys.PrefetchStreamed"(ptr nest %c, i64 %p) {
  %q = inttoptr i64 %p to ptr
  call void @llvm.prefetch.p0(ptr %q, i32 0, i32 0, i32 1)
  ret void
}

define void @"runtime.memmove"(ptr nest %c, ptr %to, ptr %from, i64 %n) {
  %large = icmp uge i64 %n, 2048
  br i1 %large, label %rt, label %libc
rt:
  call void @rt_memmove(ptr %to, ptr %from, i64 %n)
  ret void
libc:
  call void @llvm.memmove.p0.p0.i64(ptr %to, ptr %from, i64 %n, i1 false)
  ret void
}

define void @"runtime.memclrNoHeapPointers"(ptr nest %c, ptr %p, i64 %n) {
  call void @llvm.memset.p0.i64(ptr %p, i8 0, i64 %n, i1 false)
  ret void
}

define i8 @"runtime.memequal"(ptr nest %c, ptr %p, ptr %q, i64 %n) {
  %c = call i32 @memcmp(ptr %p, ptr %q, i64 %n)
  %e = icmp eq i32 %c, 0
  %r = zext i1 %e to i8
  ret i8 %r
}

define i64 @"internal/runtime/sys.GetCallerSP"(ptr nest %c) {
  %r = call ptr @llvm.frameaddress.p0(i32 0)
  %i = ptrtoint ptr %r to i64
  %s = add i64 %i, 16
  ret i64 %s
}

define {i64, i64, i64} @"internal/runtime/syscall/linux.Syscall6"(ptr nest %c, i64 %n, i64 %a, i64 %b, i64 %d, i64 %e, i64 %f, i64 %g) {
  %o = call {i64, i64} asm sideeffect "syscall", "={rax},={rdx},{rax},{rdi},{rsi},{rdx},{r10},{r8},{r9},~{rcx},~{r11},~{memory},~{dirflag},~{fpsr},~{flags}"(i64 %n, i64 %a, i64 %b, i64 %d, i64 %e, i64 %f, i64 %g)
  %v = extractvalue {i64, i64} %o, 0
  %w = extractvalue {i64, i64} %o, 1
  %bad = icmp ugt i64 %v, -4096
  %neg = sub i64 0, %v
  %r1 = select i1 %bad, i64 -1, i64 %v
  %r2 = select i1 %bad, i64 0, i64 %w
  %er = select i1 %bad, i64 %neg, i64 0
  %x = insertvalue {i64, i64, i64} poison, i64 %r1, 0
  %y = insertvalue {i64, i64, i64} %x, i64 %r2, 1
  %z = insertvalue {i64, i64, i64} %y, i64 %er, 2
  ret {i64, i64, i64} %z
}

define ptr @"runtime.getg"(ptr nest %c) {
  %g = call ptr asm sideeffect "movq %fs:rt_tls_g\40TPOFF, $0", "=r,~{dirflag},~{fpsr},~{flags}"()
  ret ptr %g
}

define void @"runtime.entersyscall"(ptr nest %c) {
  call void @rt_entersyscall()
  ret void
}

define void @"runtime.entersyscallblock"(ptr nest %c) {
  call void @rt_entersyscallblock()
  ret void
}

define double @"math.Floor"(ptr nest %c, double %x) {
  %r = call double @llvm.floor.f64(double %x)
  ret double %r
}

define double @"math.Ceil"(ptr nest %c, double %x) {
  %r = call double @llvm.ceil.f64(double %x)
  ret double %r
}

define double @"math.Trunc"(ptr nest %c, double %x) {
  %r = call double @llvm.trunc.f64(double %x)
  ret double %r
}

define double @"math.RoundToEven"(ptr nest %c, double %x) {
  %r = call double @llvm.roundeven.f64(double %x)
  ret double %r
}

define double @"math.floor"(ptr nest %c, double %x) {
  %r = call double @llvm.floor.f64(double %x)
  ret double %r
}

define i64 @"math/bits.OnesCount64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctpop.i64(i64 %x)
  ret i64 %r
}

define i64 @"math/bits.OnesCount"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctpop.i64(i64 %x)
  ret i64 %r
}

define i64 @"math/bits.OnesCount32"(ptr nest %c, i32 %x) {
  %r = call i32 @llvm.ctpop.i32(i32 %x)
  %z = zext i32 %r to i64
  ret i64 %z
}

define i64 @"math/bits.OnesCount16"(ptr nest %c, i16 %x) {
  %r = call i16 @llvm.ctpop.i16(i16 %x)
  %z = zext i16 %r to i64
  ret i64 %z
}

define i64 @"math/bits.OnesCount8"(ptr nest %c, i8 %x) {
  %r = call i8 @llvm.ctpop.i8(i8 %x)
  %z = zext i8 %r to i64
  ret i64 %z
}

define i64 @"internal/runtime/sys.OnesCount64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctpop.i64(i64 %x)
  ret i64 %r
}

; Keeps stores in front of it from being moved behind later ones. The processor keeps them in order.
define void @"runtime.publicationBarrier"(ptr nest %c) {
  fence release
  ret void
}

define i64 @"internal/runtime/sys.TrailingZeros64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.cttz.i64(i64 %x, i1 false)
  ret i64 %r
}

define i64 @"internal/runtime/sys.TrailingZeros32"(ptr nest %c, i32 %x) {
  %r = call i32 @llvm.cttz.i32(i32 %x, i1 false)
  %z = zext i32 %r to i64
  ret i64 %z
}

define i64 @"internal/runtime/sys.TrailingZeros8"(ptr nest %c, i8 %x) {
  %w = zext i8 %x to i32
  %g = or i32 %w, 256
  %r = call i32 @llvm.cttz.i32(i32 %g, i1 true)
  %z = zext i32 %r to i64
  ret i64 %z
}

define i64 @"math/bits.TrailingZeros8"(ptr nest %c, i8 %x) {
  %w = zext i8 %x to i32
  %g = or i32 %w, 256
  %r = call i32 @llvm.cttz.i32(i32 %g, i1 true)
  %z = zext i32 %r to i64
  ret i64 %z
}

define i64 @"internal/runtime/sys.LeadingZeros8"(ptr nest %c, i8 %x) {
  %r = call i8 @llvm.ctlz.i8(i8 %x, i1 false)
  %z = zext i8 %r to i64
  ret i64 %z
}

define i64 @"internal/runtime/sys.Len64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctlz.i64(i64 %x, i1 false)
  %n = sub i64 64, %r
  ret i64 %n
}

define i64 @"internal/runtime/sys.LeadingZeros64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.ctlz.i64(i64 %x, i1 false)
  ret i64 %r
}

define i64 @"internal/runtime/sys.Len8"(ptr nest %c, i8 %x) {
  %w = zext i8 %x to i64
  %r = call i64 @llvm.ctlz.i64(i64 %w, i1 false)
  %n = sub i64 64, %r
  ret i64 %n
}

define i64 @"math/bits.Len8"(ptr nest %c, i8 %x) {
  %w = zext i8 %x to i64
  %r = call i64 @llvm.ctlz.i64(i64 %w, i1 false)
  %n = sub i64 64, %r
  ret i64 %n
}

define i64 @"math/bits.Len16"(ptr nest %c, i16 %x) {
  %w = zext i16 %x to i64
  %r = call i64 @llvm.ctlz.i64(i64 %w, i1 false)
  %n = sub i64 64, %r
  ret i64 %n
}

define i64 @"math/bits.TrailingZeros16"(ptr nest %c, i16 %x) {
  %w = zext i16 %x to i32
  %g = or i32 %w, 65536
  %r = call i32 @llvm.cttz.i32(i32 %g, i1 true)
  %z = zext i32 %r to i64
  ret i64 %z
}

define {i64, i64} @"math/bits.Add64"(ptr nest %c, i64 %x, i64 %y, i64 %in) {
  %a = call {i64, i1} @llvm.uadd.with.overflow.i64(i64 %x, i64 %y)
  %s = extractvalue {i64, i1} %a, 0
  %o = extractvalue {i64, i1} %a, 1
  %b = call {i64, i1} @llvm.uadd.with.overflow.i64(i64 %s, i64 %in)
  %t = extractvalue {i64, i1} %b, 0
  %p = extractvalue {i64, i1} %b, 1
  %q = or i1 %o, %p
  %out = zext i1 %q to i64
  %r = insertvalue {i64, i64} poison, i64 %t, 0
  %u = insertvalue {i64, i64} %r, i64 %out, 1
  ret {i64, i64} %u
}

define {i64, i64} @"math/bits.Add"(ptr nest %c, i64 %x, i64 %y, i64 %in) {
  %a = call {i64, i1} @llvm.uadd.with.overflow.i64(i64 %x, i64 %y)
  %s = extractvalue {i64, i1} %a, 0
  %o = extractvalue {i64, i1} %a, 1
  %b = call {i64, i1} @llvm.uadd.with.overflow.i64(i64 %s, i64 %in)
  %t = extractvalue {i64, i1} %b, 0
  %p = extractvalue {i64, i1} %b, 1
  %q = or i1 %o, %p
  %out = zext i1 %q to i64
  %r = insertvalue {i64, i64} poison, i64 %t, 0
  %u = insertvalue {i64, i64} %r, i64 %out, 1
  ret {i64, i64} %u
}

define {i64, i64} @"internal/runtime/math.Add64"(ptr nest %c, i64 %x, i64 %y, i64 %in) {
  %a = call {i64, i1} @llvm.uadd.with.overflow.i64(i64 %x, i64 %y)
  %s = extractvalue {i64, i1} %a, 0
  %o = extractvalue {i64, i1} %a, 1
  %b = call {i64, i1} @llvm.uadd.with.overflow.i64(i64 %s, i64 %in)
  %t = extractvalue {i64, i1} %b, 0
  %p = extractvalue {i64, i1} %b, 1
  %q = or i1 %o, %p
  %out = zext i1 %q to i64
  %r = insertvalue {i64, i64} poison, i64 %t, 0
  %u = insertvalue {i64, i64} %r, i64 %out, 1
  ret {i64, i64} %u
}

define {i64, i64} @"math/bits.Sub64"(ptr nest %c, i64 %x, i64 %y, i64 %in) {
  %a = call {i64, i1} @llvm.usub.with.overflow.i64(i64 %x, i64 %y)
  %s = extractvalue {i64, i1} %a, 0
  %o = extractvalue {i64, i1} %a, 1
  %b = call {i64, i1} @llvm.usub.with.overflow.i64(i64 %s, i64 %in)
  %t = extractvalue {i64, i1} %b, 0
  %p = extractvalue {i64, i1} %b, 1
  %q = or i1 %o, %p
  %out = zext i1 %q to i64
  %r = insertvalue {i64, i64} poison, i64 %t, 0
  %u = insertvalue {i64, i64} %r, i64 %out, 1
  ret {i64, i64} %u
}

define {i64, i64} @"math/bits.Sub"(ptr nest %c, i64 %x, i64 %y, i64 %in) {
  %a = call {i64, i1} @llvm.usub.with.overflow.i64(i64 %x, i64 %y)
  %s = extractvalue {i64, i1} %a, 0
  %o = extractvalue {i64, i1} %a, 1
  %b = call {i64, i1} @llvm.usub.with.overflow.i64(i64 %s, i64 %in)
  %t = extractvalue {i64, i1} %b, 0
  %p = extractvalue {i64, i1} %b, 1
  %q = or i1 %o, %p
  %out = zext i1 %q to i64
  %r = insertvalue {i64, i64} poison, i64 %t, 0
  %u = insertvalue {i64, i64} %r, i64 %out, 1
  ret {i64, i64} %u
}

define {i64, i64} @"math/bits.Mul"(ptr nest %c, i64 %x, i64 %y) {
  %a = zext i64 %x to i128
  %b = zext i64 %y to i128
  %m = mul i128 %a, %b
  %h = lshr i128 %m, 64
  %hi = trunc i128 %h to i64
  %lo = trunc i128 %m to i64
  %r = insertvalue {i64, i64} poison, i64 %hi, 0
  %s = insertvalue {i64, i64} %r, i64 %lo, 1
  ret {i64, i64} %s
}

define {i64, i64} @"internal/runtime/math.Mul64"(ptr nest %c, i64 %x, i64 %y) {
  %a = zext i64 %x to i128
  %b = zext i64 %y to i128
  %m = mul i128 %a, %b
  %h = lshr i128 %m, 64
  %hi = trunc i128 %h to i64
  %lo = trunc i128 %m to i64
  %r = insertvalue {i64, i64} poison, i64 %hi, 0
  %s = insertvalue {i64, i64} %r, i64 %lo, 1
  ret {i64, i64} %s
}

define {i64, i8} @"internal/runtime/math.MulUintptr"(ptr nest %c, i64 %x, i64 %y) {
  %a = call {i64, i1} @llvm.umul.with.overflow.i64(i64 %x, i64 %y)
  %p = extractvalue {i64, i1} %a, 0
  %o = extractvalue {i64, i1} %a, 1
  %b = zext i1 %o to i8
  %r = insertvalue {i64, i8} poison, i64 %p, 0
  %s = insertvalue {i64, i8} %r, i8 %b, 1
  ret {i64, i8} %s
}

define {i64, i64} @"math/bits.divide"(ptr nest %c, i64 %hi, i64 %lo, i64 %y) {
  %r = call {i64, i64} asm "divq $4", "={ax},={dx},{ax},{dx},r,~{dirflag},~{fpsr},~{flags}"(i64 %lo, i64 %hi, i64 %y)
  ret {i64, i64} %r
}

; Sets of slots have one bit for each, as in gc for amd64, see bitset in internal/runtime/maps/group.go.

define i64 @"internal/runtime/maps.ctrlGroupMatchH2"(ptr nest %c, i64 %g, i64 %h) {
  %v = bitcast i64 %g to <8 x i8>
  %t = trunc i64 %h to i8
  %i = insertelement <8 x i8> poison, i8 %t, i64 0
  %s = shufflevector <8 x i8> %i, <8 x i8> poison, <8 x i32> zeroinitializer
  %m = icmp eq <8 x i8> %v, %s
  %b = bitcast <8 x i1> %m to i8
  %r = zext i8 %b to i64
  ret i64 %r
}

define i64 @"internal/runtime/maps.ctrlGroupMatchEmpty"(ptr nest %c, i64 %g) {
  %v = bitcast i64 %g to <8 x i8>
  %m = icmp eq <8 x i8> %v, <i8 -128, i8 -128, i8 -128, i8 -128, i8 -128, i8 -128, i8 -128, i8 -128>
  %b = bitcast <8 x i1> %m to i8
  %r = zext i8 %b to i64
  ret i64 %r
}

define i64 @"internal/runtime/maps.ctrlGroupMatchEmptyOrDeleted"(ptr nest %c, i64 %g) {
  %v = bitcast i64 %g to <8 x i8>
  %m = icmp slt <8 x i8> %v, zeroinitializer
  %b = bitcast <8 x i1> %m to i8
  %r = zext i8 %b to i64
  ret i64 %r
}

define i64 @"internal/runtime/maps.ctrlGroupMatchFull"(ptr nest %c, i64 %g) {
  %v = bitcast i64 %g to <8 x i8>
  %m = icmp sge <8 x i8> %v, zeroinitializer
  %b = bitcast <8 x i1> %m to i8
  %r = zext i8 %b to i64
  ret i64 %r
}

define i64 @"internal/runtime/maps.bitsetFirst"(ptr nest %c, i64 %b) {
  %r = call i64 @llvm.cttz.i64(i64 %b, i1 false)
  ret i64 %r
}

define i64 @"internal/runtime/maps.bitsetRemoveBelow"(ptr nest %c, i64 %b, i64 %i) {
  %s = lshr i64 %b, %i
  %r = shl i64 %s, %i
  ret i64 %r
}

define i8 @"internal/runtime/maps.bitsetLowestSet"(ptr nest %c, i64 %b) {
  %t = trunc i64 %b to i8
  %r = and i8 %t, 1
  ret i8 %r
}

define i64 @"internal/runtime/maps.bitsetShiftOutLowest"(ptr nest %c, i64 %b) {
  %r = lshr i64 %b, 1
  ret i64 %r
}

define {i64, i64} @"math/big.mulAddWWW_g"(ptr nest %c, i64 %x, i64 %y, i64 %z) {
  %a = zext i64 %x to i128
  %b = zext i64 %y to i128
  %d = zext i64 %z to i128
  %m = mul nuw i128 %a, %b
  %n = add nuw i128 %m, %d
  %h = lshr i128 %n, 64
  %hi = trunc i128 %h to i64
  %lo = trunc i128 %n to i64
  %r = insertvalue {i64, i64} poison, i64 %hi, 0
  %s = insertvalue {i64, i64} %r, i64 %lo, 1
  ret {i64, i64} %s
}

define i64 @"internal/runtime/sys.Bswap64"(ptr nest %c, i64 %x) {
  %r = call i64 @llvm.bswap.i64(i64 %x)
  ret i64 %r
}

define i32 @"internal/runtime/sys.Bswap32"(ptr nest %c, i32 %x) {
  %r = call i32 @llvm.bswap.i32(i32 %x)
  ret i32 %r
}

; Rotations with any count, also variable (design/o3/11-small-ones.md): fshl takes the count modulo the width, as Go's uint(k) & (N-1).
define i8 @"math/bits.RotateLeft8"(ptr nest %c, i8 %x, i64 %k) {
  %n = trunc i64 %k to i8
  %r = call i8 @llvm.fshl.i8(i8 %x, i8 %x, i8 %n)
  ret i8 %r
}

define i16 @"math/bits.RotateLeft16"(ptr nest %c, i16 %x, i64 %k) {
  %n = trunc i64 %k to i16
  %r = call i16 @llvm.fshl.i16(i16 %x, i16 %x, i16 %n)
  ret i16 %r
}

define i32 @"math/bits.RotateLeft32"(ptr nest %c, i32 %x, i64 %k) {
  %n = trunc i64 %k to i32
  %r = call i32 @llvm.fshl.i32(i32 %x, i32 %x, i32 %n)
  ret i32 %r
}

define i64 @"math/bits.RotateLeft64"(ptr nest %c, i64 %x, i64 %k) {
  %r = call i64 @llvm.fshl.i64(i64 %x, i64 %x, i64 %k)
  ret i64 %r
}

define i64 @"math/bits.RotateLeft"(ptr nest %c, i64 %x, i64 %k) {
  %r = call i64 @llvm.fshl.i64(i64 %x, i64 %x, i64 %k)
  ret i64 %r
}
