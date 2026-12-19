# dyigo (DYI — Dive, Yield, Innovate)

A compiler for Go **1.27.4** written in Rust, generating code through LLVM 18, with a Rust port of the Go runtime. The official Go
distribution is the submodule `reference/go`: its standard library is compiled from source, and it is the reference for all
behaviour. The only target is x86-64 Linux.

The aim is programs that are **faster than those of the official compiler (gc)**, by LLVM's optimiser and by optimisations that gc
leaves out to compile quickly. Compiling takes longer in return.

## Status

- **Language:** all of Go 1.27. Of the official tests in `reference/go/test`, 2423 pass, one fails (it needs precise scanning of
  stacks), and 10 need something unsupported.
- **Standard library:** compiled from the official sources, with small adaptations in `overlay/`; nearly all of its own tests pass.
- **Runtime:** the scheduler is ported to Rust. The allocator and the concurrent garbage collector are gc's Go code.
- **Also supported:**
  - cgo, both ways;
  - Go assembly of third-party packages, assembled by gc's assembler;
  - modules with `replace`, `vendor` and the module cache;
  - CPU profiles.
- **Not supported:** the execution tracer, `-race`, `-cover`, fuzzing, `-buildmode=pie` and other build modes, and downloading
  modules.

Details and plans: [TODO.md](TODO.md). Designs: [design/](design/README.md).

## Installing and using it on your own code

**Requirements:**
- Rust (stable), a C compiler, `lld`, and the LLVM 18 shared library: `libllvm18` on Debian and Ubuntu, no development files. If it
  is somewhere unusual, set `DYIGO_LLVM_LIB` to the `.so` file when running `cargo build`.
- An installed Go (1.24.6 or later), to build gc's tools once.

**Build:**

    git clone https://github.com/ryogrid/dyigo.git
    cd dyigo
    git submodule update --init     # reference/go, about 1 GB, from go.googlesource.com
    cargo build --release           # target/release/dyigo and its runtime, target/release/libdyigo_rt.a
    tools/build-oracle.sh           # gc 1.27.4 in target/oracle

**Why gc's tools are needed.** dyigo uses gc's `cgo` tool and its assembler from `target/oracle`:
- `cgo` for `net` and `os/user` (as gc does), so for nearly every program that uses the network;
- the assembler for third-party `.s` files.

Without `target/oracle`, such programs fail to build. Build with `CGO_ENABLED=0` to avoid needing `cgo`. Or name the tools with
`DYIGO_CGO` and `DYIGO_ASM`.

**Keep the clone where it is.** The compiler finds `reference/go`, `overlay/` and `target/oracle` through the path of the clone,
fixed at build time. It finds `libdyigo_rt.a` next to its own executable.

**Calling it from anywhere.** Put it on your `PATH`. A symbolic link works, because the runtime library is found next to the real
file:

    ln -s "$PWD/target/release/dyigo" ~/.local/bin/dyigo     # or: export PATH="$PWD/target/release:$PATH"

Then, in your own module (or with single files):

    cd ~/src/myproject
    /path/to/dyigo/target/oracle/bin/go mod download     # only with dependencies: dyigo downloads nothing
    dyigo build -o myprog ./cmd/myprog
    dyigo run .
    dyigo test ./...

**No environment variables are needed.** These flags and variables are the ones most often useful (`dyigo` alone lists all
flags):

| Flag or variable | Meaning |
|---|---|
| `-o file` | output of `build` |
| `-march=v1` … `v4`, `zen3`, `native`; or `GOAMD64` | the processor the program needs (below) |
| `-tags=a,b`, `-O0`, `-pgo=file` | build tags; no optimisation; a CPU profile (`default.pgo` is used if present, as with gc) |
| `GOMODCACHE`, `GOPATH` | where the module cache is, as for `go` (default `~/go/pkg/mod`) |
| `CGO_ENABLED`, `CC`, `CGO_CFLAGS`, … | as for `go` |
| `DYIGO_CACHE` | the build cache, `~/.cache/dyigo` by default; `off` disables it |

### The default target requires x86-64-v3 and more

**By default dyigo's programs need x86-64-v3 (AVX2, FMA, BMI2) plus AES, PCLMUL, VAES, VPCLMULQDQ, SHA and ADX, and are tuned for
AMD Zen 3.** gc's default is x86-64-v1.

**On other processors.** Where these are missing, the program prints that it needs such a processor and exits with status 1, as
gc's programs do. That includes:
- all Intel processors before Ice Lake;
- AMD Zen 1 and Zen 2, which have no VAES.

**Choosing the level.**
- `-march=v1` gives programs for any x86-64.
- `-march=v3` matches gc with `GOAMD64=v3`.
- `-march=native` takes the highest of `v4`, `zen3`, `v3` and `v2` that the building machine supports.

## Performance against gc

Ratios are **dyigo / gc**: below 1 means dyigo is faster or smaller.

**Common conditions.**

| | |
|---|---|
| gc | go1.27.4 with `GOAMD64=v3`, so that both compilers use AVX2 and FMA |
| dyigo | its default target |
| Machine | AMD Ryzen 7 5700X (Zen 3, 8 cores, 16 threads, 32 MB L3), 31 GB of memory, Ubuntu 24.04 under WSL2 (Linux 6.18) |
| Frequency | not fixed |
| Other load | other jobs ran at times |

### goopg (a PostgreSQL clone in Go, about 700 k lines)

2026-12-19, dyigo at commit `f0254e9`.

| | gc | dyigo | dyigo / gc |
|---|---|---|---|
| TPC-H SF 1, elapsed time per query, geometric mean, `GOGC=off` | | | **0.82, 0.83** |
| The same with `GOGC=100` | | | **0.81, 0.84** |
| TPC-H, CPU time of the server per round, `GOGC=off` | 271 s | 180 s | **0.67** |
| TPC-H, peak RSS of the server, `GOGC=off` | 7.1 GB | 7.2 GB | 1.01 |
| `pgbench -S`, user-mode instructions per transaction | 829 k | 662 k | **0.80** |
| `pgbench -S`, user-mode cycles per transaction | 1 200 k | 1 011 k | **0.84** |
| Size of the executable | 61 MB | 85 MB | 1.38 |
| Build without a cache | 42 s | 89–173 s | 2–4 |

**TPC-H.**
- **The data** is at scale factor 1, loaded once.
- **Each round** starts one server per binary, with `GOMEMLIMIT=8GiB` and a memory limit of 12 GB. A client on the same machine runs
  the 22 queries one after another, three times: a warm-up and two measured runs.
- **Three rounds** per setting of `GOGC`, the binaries alternating.
- **The ratio** is the geometric mean, over the queries, of the median times. Q15's three statements count separately, and queries
  under 0.05 s are left out.
- **Both orders.** The whole was run twice, gc first and dyigo first: the two values in the table.

**pgbench.** `pgbench -S` (select only) on pgbench's tables at scale 10, 100 clients and 4 threads for 8 s after 3 s of warm-up,
`GOGC=100`. `perf stat` counts the server's user-mode instructions and cycles, divided by the transactions. Six rounds, the same
order in each; the mean.

The measuring scripts are not part of this repository.

### golang/benchmarks: bent and sweet

2026-12-17, commit `395448a`. Method, data and per-benchmark results: [analysis/perf](analysis/perf/README.md).

**bent** (99 microbenchmarks of 47 packages)
- **0.815** on the geometric mean of time.
- 75 benchmarks are more than 5 % faster, 13 more than 5 % slower.
- **How:** each suite's test binary is built by both compilers and run with `-test.benchmem -test.short -test.count=1`, `GOGC=100`.
  Six rounds, the order alternating; the median per benchmark.

**sweet** (7 programs: etcd, tile38, bleve, markdown, gopher-lua, biogo-igor and biogo-krishna)
- **0.947** on the geometric mean of time.
- From 0.86 (biogo-igor) to 1.12 (etcd Put, within the noise).
- **How:** `sweet run -count 6` with its defaults; not pinned to processors.

**A pure-Go FFT** ([bench/fft](bench/fft/README.md)): 0.78–0.89 on `complex128` data, 0.91–0.94 over the whole run. Pinned to one
processor, seven interleaved rounds.

### Costs

- **Memory.**
  - On sweet, peak RSS is 1.20 of gc's on the geometric mean, and 1.5 in etcd.
  - Large heaps are the same as gc's (goopg above).
  - The difference is a fixed overhead (larger code, libc, the runtime's metadata) plus about a page of stack per goroutine, against
    2 to 8 KiB with gc, so programs with many goroutines feel it most.
- **Size and build time.** Executables are about 40 % larger; builds without a cache take 2 to 4 times as long. The build cache
  makes rebuilds after small changes fast.
- **Slower cases in bent.**
  - Code generated by msgp in minio: 1.1–1.25.
  - Small inputs to packages that call Go assembly through dyigo's ABI0 wrappers: xxhash `DigestBytes/100B`, 1.57.
  - go-metrics' Histogram: 1.34.
  - P-256 in go-ethereum's ecies: 1.18.

### Which programs gain

**Gain most: CPU-bound Go code.**
- Parsers and codecs: protobuf, capnproto, thrift and JSON (bent: 0.34–0.64).
- Query execution: goopg.
- Data structures: tries and bit arrays.
- Loops over slices and arrays that LLVM can vectorise.

These gain from LLVM's optimiser, deeper inlining, more objects on the stack and fewer bounds checks.

**Gain little or nothing:**
- programs bound by I/O, the network or system calls;
- programs whose time is in the runtime: allocation, garbage collection, maps, channels and scheduling are much the same code as
  gc's;
- code in assembly: crypto and hashing in the standard library, and packages with `.s` files;
- many small goroutines, where memory grows;
- tools that are built far more often than they run.

## Development

Tests: `cargo test --workspace`; the official tests with `target/debug/dyigo-testdir --ratchet tests/expected-pass.txt`; library
packages with `target/debug/dyigo test -short <packages>`; differential tests against gc in `tests/diff`.

## Licence

BSD-style, as Go itself: see [LICENSE](LICENSE) and [NOTICE](NOTICE). This project is not affiliated with or endorsed by Google or
the Go project.
