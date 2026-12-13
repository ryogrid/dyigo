# 05. cgo and the C ABI

## What "same ABI" means

Everything C can observe is identical to go1.27.4:

1. layout, size and alignment of Go types shared with C, and the contents of
   `_cgo_export.h` (`GoInt`, `GoString`, `GoSlice`, ...);
2. symbols and prototypes of `//export` functions;
3. the contract of the C side of `runtime/cgo`: `crosscall2`, `_cgo_init`,
   `_cgo_thread_start`, `_cgo_topofstack`, `_cgo_panic`, ...;
4. artefacts of `-buildmode=c-archive` and `c-shared`.

## Approach

The official `cmd/cgo` is used unchanged (D9). For `C.f(x)` it generates a C
wrapper `_cgo_<hash>_Cfunc_f(void *v)`, compiled by the C compiler, which unpacks
a struct of arguments and calls `f`. C's calling convention is therefore handled
by the C compiler and never by us. dyigo must provide:

- **Directives**: `//go:cgo_import_static`, `cgo_import_dynamic`,
  `cgo_export_static`, `cgo_export_dynamic`, `cgo_ldflag`, `cgo_unsafe_args`.
  With an external linker these map to ordinary LLVM declarations and flags.
- **`runtime.cgocall(fn, arg)`**: enter syscall state, switch to the system
  stack, call `fn(arg)` with the C convention, switch back, exit syscall.
- **Argument frames**: `//go:cgo_unsafe_args` takes the address of the first
  parameter (or result, if there are none) and treats **parameters and results** as
  one contiguous C struct. Codegen gives such functions a single zeroed frame
  `{params, padding, results}` with C layout, and reads the results back from it.
  `cgocall` returns `errno` as an `int32`.
- **Callbacks**: `crosscall2(fn, frame, n, ctxt)` keeps its C signature and is
  rewritten in assembly for our stack switching, then runs the port of
  `cgocallbackg`. Threads created by C get an M through `needm`.
- **Thread and start-up contract** (`libcgo.h`, `gcc_libinit_unix.c`):
  `crosscall2(NULL, g, 0, 0)` means `dropm`, `_cgo_bindm`, `_cgo_pthread_key_created`,
  `set_crosscall2`, `_cgo_wait_runtime_init_done`, `_cgo_getstackbound`,
  `SetCgoTraceback`. C writes the first two words of `g` (stack bounds) and reads
  `ThreadStart`, so their layouts are fixed.
- **Library modes**: the entry `_rt0_amd64_lib` and the signal rules for programs
  whose `main` is not Go (`signal_unix.go`).
- `cgoCheckPointer`, `cgoCheckResult`, `cgo.Handle` and `runtime.Pinner`.

`src/runtime/cgo/*.c` and `*.S` are compiled from the official tree, unchanged (D11)
and excluding files for other systems. The prebuilt ThreadSanitizer objects in
`src/runtime/race` are C++ as well; they keep `-race` possible later, although it is
not a goal now. Programs
using cgo always use the C compiler as the linker.

## Bootstrapping

`cmd/cgo` is a Go program. Until dyigo can compile it (M7) it is built from
the official toolchain, produced by `make.bash` on a *copy* of `reference/go` (which
accepts 1.24.6 or later as bootstrap). A direct `go build` fails because the module
requires Go 1.27. The same toolchain serves as the oracle in 07.

## Verification

`cmd/cgo/internal/test*` from the oracle. Additionally a differential test
builds the same cgo packages with the official toolchain and compares generated
headers, exported symbols, and struct layouts as seen by C.
