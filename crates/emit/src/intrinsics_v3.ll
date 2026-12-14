; As intrinsics.ll, for level 3 of x86-64.

define double @"math.FMA"(ptr nest %c, double %x, double %y, double %z) {
  %r = call double @llvm.fma.f64(double %x, double %y, double %z)
  ret double %r
}
