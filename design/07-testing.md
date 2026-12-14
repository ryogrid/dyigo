# 07. Testing

## Official suites in `reference/go`

| Suite | Size at 1.27.4 | Purpose | From |
|---|---|---|---|
| `test/**` `// run` | 1078 files, 536 with no imports | Run-time behaviour | M1 |
| `test/**` `// errorcheck` | 672 | Rejected programs and messages | M2 |
| `test/**` `// compile`, `compiledir` | 531 + 125 | Accepted programs | M2 |
| `test/**` `rundir`, `runoutput` | 116 + 22 | Multi-package programs | M2 |
| `test/**` other: `build` 34, `errorcheckdir` 26, `runindir` 11, `errorcheckwithauto` 5, `errorcheckandrundir` 5, `errorcheckoutput` 4, `buildrundir` 4, `builddir` 3, `buildrun` 2 | 94 | As their base kinds | M2-M7 |
| `src/internal/types/testdata` | several hundred files | Type checker | M2 |
| Standard library `*_test.go` | - | Library, reflect, sync | M3 |
| `src/runtime/*_test.go` (portable part) | - | Engine | M5, M6 |
| `src/cmd/cgo/internal/test*` | - | cgo | M7 |

The 536 run tests without imports are the main measure of the prototype: they
need the language and the runtime but no standard library.

## The runner

`crates/testdir` ports the logic of `cmd/internal/testdir/testdir_test.go`:
directive parsing, build constraints, flags, expected output in `.out` files
(a missing file means output must be empty), and `ERROR` patterns. It runs tests
in parallel with time and memory limits and writes one line per test:

```
PASS | FAIL | UNSUPPORTED | SKIP | NA   <test>   <first line of reason>
```

`UNSUPPORTED` means the compiler said so itself. It is counted separately from
`FAIL`, and neither is counted as a pass. `NA` needs an entry with a reason in
`tests/not-applicable.txt`. Tests with compiler flags are run if the flag has a
meaning for dyigo (`-lang`, `-N`, `-l`, `-complete`) and are `NA` if it is internal to
gc.

## Tests of the standard library

`dyigo test [flags] packages...` (`crates/driver/src/test.rs`) compiles and runs
tests like `go test`: `crates/load/src/test.rs` puts the test program together, with
one variant of the tested package for all that import it, and generates the same
main package as `cmd/go`. Every package is compiled by a process of its own.
`--update FILE` and `--ratchet FILE` keep a list of passing top-level tests with
lines `package TestName`; that of this repository is `tests/expected-std.txt`.
`-c-check` stops after type checking. Tests
that run the command `go` need that of the oracle: it is taken from `bin` in
`DYIGO_GOROOT` if that exists, else from `PATH`.

Tests in `overlay/` replace original test functions of the same name.

Of package `runtime`, only the test files listed in `overlay/MANIFEST` are used.
`overlay/runtime/export_dyigo_test.go` replaces exports of things that are different here. `crash_test.go` and others run programs of
`testdata/testprog*`, which `buildTestProg` in `overlay/runtime/crash_dyigo_test.go` builds with dyigo.
Tests of the queues of the scheduler are in `crates/rt/src/proc.rs`.

## Ratchet

`tests/expected-pass.txt` lists tests that must pass. A test in the list that
stops passing fails the run; newly passing ones are added by the commit that
makes them pass. The number in `TODO.md` always comes from this file.
`--typesdata` has no list: every test must pass, except those in
`TYPESDATA_FAILURES` of `crates/testdir/src/main.rs`.

## Comparisons with gc

`tools/compare-escape.py` compares decisions of the escape analysis line by line.
`DYIGO_TIMES=1` prints how long each phase of a build takes.

## Other levels

- Rust unit tests per crate.
- **Differential tests**: programs in `tests/diff/` are run with both dyigo and
  an official toolchain, comparing stdout, stderr and exit status. Of
  tracebacks, goroutines with their states, functions and lines are compared, but
  not addresses, arguments, or files and lines of the runtime. The oracle is go1.27.4 built from
  `reference/go`, since an installed Go may be a different version.
- **GC stress**: `DYIGO_GCSTRESS=1` starts a collection at every allocation; `tests/gc/run.sh` tests write barriers
  (04, Checks).
- **LLVM verifier** runs on every module in every test.
