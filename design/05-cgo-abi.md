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
by the C compiler and never by us. Programs using cgo always use the C compiler
as the linker, so the step `-dynimport` for internal linking is not needed.

### Build

`crates/load/src/cgo.rs` does what `runCgo` of `cmd/go` does: it collects the `#cgo`
lines, checks their flags with the same tables, asks `pkg-config`, runs the tool and
parses its Go files in place of the originals; their `//line` comments keep the
positions. The driver compiles the C, C++, Objective-C, Fortran and `.S` files in
parallel and links with the C++ compiler if there is any C++ file.

- Packages outside of the standard library have the build tag `cgo` unless
  `CGO_ENABLED=0`. Those of the standard library are built as with `CGO_ENABLED=0`,
  except where `overlay/MANIFEST` has the rule `cgo` (the tests of cgo).
- The tool is `$DYIGO_CGO`, else `pkg/tool/linux_amd64/cgo` in `DYIGO_GOROOT` or in
  `target/oracle`. `CC`, `CXX`, `FC`, `PKG_CONFIG`, `CGO_CFLAGS`, `CGO_LDFLAGS_ALLOW` etc.
  have the meaning they have for `cmd/go`.
- cgo and the C compiler run for every build; their output is not cached.

### Directives

| Directive | Treatment |
|---|---|
| `cgo_import_static` | Variables linked to the symbol are external globals with exactly that name |
| `cgo_export_static` | The function is reachable |
| `cgo_export_dynamic` | Read by the loader; the names become `--export-dynamic-symbol` flags for libraries loaded later |
| `cgo_ldflag` | Ignored: the loader knows the flags, as it passed them to cgo |
| `cgo_import_dynamic` | Only for internal linking |
| `cgo_unsafe_args` | See below |

**Argument frames**: a function with `//go:cgo_unsafe_args` takes the address of its
first parameter (or result, if there are none) and treats **parameters and results** as
one contiguous C struct. Codegen gives such functions a single zeroed frame
`{params, padding to 8, results}` with C layout, and reads the results back from it
(`Emit::c_frame`). Go pointers in it are kept alive because it is on the stack.

### Calls

C functions run on g0, the stack of the thread (`crates/rt/src/cgo.rs`,
`overlay/runtime/cgo_dyigo.go`):

- **`runtime.cgocall(fn, arg)`** enters a system call for the scheduler: `sysmon` may give the P to
  another thread, and a collection scans the Go part of the stack without waiting. Then
  `rt_asmcgocall` switches to g0 and calls `fn(arg)`. The result is `errno` for calls in the
  two-value form.
- **`crosscall2(fn, frame, n, ctxt)`** has its C signature. It switches back to the goroutine, below
  the frames that called C, and leaves the system call. g0 continues below the frames of C, so that
  the goroutine can block and call C again. It is locked to the thread meanwhile.
- **Threads created by C** get an M with an extra goroutine in their first callback (`needm`), which
  stays bound to them until they end (a destructor of thread-specific data calls `dropm`).
  Callbacks wait until the packages are initialised (`runtime.rtInitDone`, which the
  program calls before `main.main`).
- Tracebacks do not show C functions: the goroutine's own stack has the calls on both sides.
- Panics pass through C frames without running anything there, as in gc. Before a deferred function of
  an outer Go frame runs, the state of the M is restored (`unwindm`).
- The main goroutine is on the first thread of the process until `main.main`, and beyond if an init
  function calls `LockOSThread`. Threads needed by locked goroutines are created by a template thread.
- `_cgo_wait_runtime_init_done`, `_cgo_topofstack` (a constant, since stacks never move),
  `_cgo_release_context`, `_cgo_panic` and the `_cgo_libc_set*` functions are provided. The C
  files of `runtime/cgo` are not used yet.
- Without goroutines that can run, programs with cgo are not reported as deadlocked,
  because C threads may call Go. The oracle behaves the same.
- Faults and `abort` in C code end the program with the oracle's message, the traceback of the
  goroutine and status 2. On a thread of C code alone, the signal has its default action.

`cgoCheckPointer` and `cgoCheckResult` are the official code. The heap does not know the
types of objects, so for pointers of unknown type (`unsafe.Pointer`) every word of the
object counts that has the value of a Go pointer, even if it is a `uintptr`.

### Later (M7)

- **Thread and start-up contract** (`libcgo.h`, `gcc_libinit_unix.c`):
  `crosscall2(NULL, g, 0, 0)` means `dropm`, `_cgo_bindm`, `_cgo_pthread_key_created`,
  `set_crosscall2`, `_cgo_getstackbound`, `SetCgoTraceback`. C writes the first two words of
  `g` (stack bounds) and reads `ThreadStart`, so their layouts are fixed.
  `src/runtime/cgo/*.c` and `*.S` are then compiled from the official tree, unchanged (D11)
  and excluding files for other systems. The prebuilt ThreadSanitizer objects in
  `src/runtime/race` are C++ as well; they keep `-race` possible later, although it is
  not a goal now.
- **Library modes**: the entry `_rt0_amd64_lib` and the signal rules for programs
  whose `main` is not Go (`signal_unix.go`), forwarding of signals to handlers of C code.
- cgo in the standard library (`net`, `os/user`), SWIG.
- `GOEXPERIMENT=cgocheck2` needs write barriers.
- `checkLinkerInputFile` of `cmd/go`, which looks for linker scripts and spec files
  in the directory of a package, and caching of C objects.

## Bootstrapping

`cmd/cgo` is a Go program. Until dyigo can compile it (M7) it is built from
the official toolchain, produced by `make.bash` on a *copy* of `reference/go` (which
accepts 1.24.6 or later as bootstrap). A direct `go build` fails because the module
requires Go 1.27. The same toolchain serves as the oracle in 07.

## Verification

- `tests/diff/cgo` is built by dyigo and by the oracle and must print the same: structs,
  unions, bit fields, arrays, enums, large structs by value, errno, callbacks, C threads,
  collections during calls, checks of pointers. It also runs with a collection at every
  allocation.
- `dyigo test cmd/cgo/internal/test`. Three tests fail: `Test10303` needs variables on
  the stack (M4), `Test45451` a `reflect.New` that refuses incomplete C types, and
  `TestCallbackCallers` lists functions of the oracle's stack switch.
- `crash_cgo_test.go` of package runtime, see 07.
- The other suites next to it (`testerrors`, `testlife`, `teststdio`, `testso`) run the command
  `go`. They can be run with a script in its place that calls dyigo.
- M7: compare generated headers, exported symbols, and struct layouts as seen by C.
