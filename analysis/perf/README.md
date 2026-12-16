# dyigo against gc on golang/benchmarks (bent and sweet)

December 2026. The suites `bent` and `sweet` of [golang/benchmarks](https://github.com/golang/benchmarks), built by the official
compiler with `GOAMD64=v3` and by dyigo (target level `zen3`, see below), run alternately on the same machine.

## Summary

| Suite | Benchmarks compared | Time, geometric mean of dyigo / gc | dyigo faster by > 5 % | dyigo slower by > 5 % |
|---|---|---|---|---|
| bent (`benchmarks-100.toml`) | 85, from 41 of the 47 suites | **0.80** | 67 | 7 |
| sweet | 7 benchmarks of 6 programs | **1.03** | 2 | 1 |

- In bent, made of micro-benchmarks of third-party packages, dyigo's binaries take on average 20 % less time. Where both allocate,
  they allocate fewer objects (0.84) and bytes (0.96), likely from dyigo's escape analysis; in 4 more benchmarks dyigo allocates nothing
  where gc does. The losses are few; two of them have verified or very likely causes.
- In sweet, made of whole programs, the result is mixed: markdown is 17 % faster, gopher-lua 5 % and biogo-krishna 2 %; bleve-index and
  etcd are the same within the noise; biogo-igor is 59 % slower, with `memmove` taking 30 % of its time. dyigo's programs use 39 % more
  peak resident memory.
- dyigo built 41 of bent's 47 suites (gc all 47) and 6 of the 7 sweet programs that run on this machine (not tile38). All 7 failures
  are Go assembly without a portable alternative in a dependency, which dyigo does not compile (design/goasm designs support for it).

## What was compared

| | |
|---|---|
| Baseline | gc go1.27.4, built from the official sources (the oracle of this repository, `tools/build-oracle.sh`), `GOAMD64=v3` |
| Candidate | dyigo, commit `33ed56d` of this repository, default target level `zen3` (x86-64-v3 with AES, SHA and CLMUL, tuned for Zen 3), LLVM 18, built with rustc 1.99.1 |
| Benchmarks | golang/benchmarks commit `a599e56fae8d05d394f490074de90fbc42e26cc6`; bent's `configs/suites.toml` and `configs/benchmarks-100.toml`; sweet v0.3.0 and its assets v0.3.0 |
| Machine | AMD Ryzen 7 5700X (Zen 3, 8 cores, 16 threads), 31 GB of memory; Ubuntu 24.04 under WSL2 (a Hyper-V guest, Linux 6.18), no CPU pinning, frequency not fixed |

The target levels differ: dyigo builds for Zen 3 with AES, SHA and CLMUL besides v3, gc for plain v3 (its only choice besides v4). dyigo
builds every package with the tags `purego` and `noasm` and uses no Go assembly; its runtime replaces the assembly of the standard
library, and as of this work SHA-256, SHA-1, AES and GCM use the processor's instructions as gc's assembly does. Where a third-party
package has assembly and a pure-Go alternative selected by `purego` or `noasm`, dyigo builds the alternative while gc uses the
assembly; this is part of what is measured.

## Method

**bent.** bent's own driver builds with a GOROOT's `go test -c`, which dyigo does not provide, so a script does what bent does
([scripts/bent.py](scripts/bent.py)): for each suite a module `build` with `go get -t repo@version` (by gc, which downloads; dyigo
reads the module cache), then `go test -vet=off -c` with `GOAMD64=v3` and `dyigo test -c`, with the suite's build flags. Unlike bent it
does not pass `-a` (which only bypasses gc's build cache). Each binary runs once per benchmark pattern of the suite with
`-test.run=^$ -test.bench=<pattern> -test.benchmem -test.short -test.count=1 -test.timeout=20m` and `GOGC=100`, in a writable copy of
the package's directory. Six rounds; in each round every suite runs both binaries, the order alternating between rounds.

**sweet.** sweet builds each program with `GOROOT/bin/go build -o OUT` in the program's directory. For dyigo a GOROOT whose `bin/go`
passes `go build` to `dyigo build` and everything else to gc's `go` ([scripts/dyigo-goroot-go.sh](scripts/dyigo-goroot-go.sh),
configuration [scripts/sweet-config.toml](scripts/sweet-config.toml)). The script ignores `-tags`, `-ldflags`, `-gcflags` and `-pgo`;
sweet passes none of them for the programs measured, but etcd's own build script passes `-ldflags -X` for its version string, which
dyigo's build then lacks. `sweet run -count 6` alternates the configurations in each run. sweet builds its own drivers and load
generators with the same toolchain, so in etcd both the server and the client are dyigo's.

**Comparison.** benchstat (golang.org/x/perf, `go install golang.org/x/perf/cmd/benchstat@latest`) and
[scripts/summary.py](scripts/summary.py): the median of each benchmark's six results, the ratio dyigo / gc, geometric means per unit,
each benchmark weighted equally (suites with more benchmarks count more). Benchmarks with a median of zero (allocations) are left
out of that unit's mean. The counts "faster or slower by more than 5 %" use the medians, not significance tests; with six runs,
benchstat's smallest p-value is 0.002 and differences of 2 to 3 % are not resolved.

**Conditions.** The machine was shared and under other load at times (load averages of 0.2 to 7 at the start and end of the runs).
bent's micro-benchmarks repeat until a time is stable, and both binaries of a suite run back to back, which keeps the comparison fair,
but results with a large spread (benchstat's ±) should be read with that in mind.

## Results: bent

Raw results: [data/bent/gc-v3.txt](data/bent/gc-v3.txt), [data/bent/dyigo.txt](data/bent/dyigo.txt); benchstat:
[data/bent/benchstat.txt](data/bent/benchstat.txt); every benchmark: [data/bent/table.md](data/bent/table.md);
[data/bent/summary.txt](data/bent/summary.txt).

| Unit | Benchmarks | dyigo / gc, geometric mean |
|---|---|---|
| time (ns/op) | 85 | 0.802 |
| bytes allocated (B/op), both non-zero | 58 | 0.956 |
| allocations (allocs/op), both non-zero | 58 | 0.835 |
| allocations: both zero / only dyigo zero / only gc zero | 23 / 4 / 0 | |

The ten largest gains: `whisperv6.DecryptionSymInvalid` 0.09, `xxhash.DigestBytes/100B` 0.25, `go-datastructures/trie/yfast.Iterator`
0.30, `capnproto2.Unmarshal_Reuse` 0.35 and `Growth_MultiSegment` 0.47, `go-datastructures/bitarray.CompressedIntersects` 0.48,
`gxui/interval.General` 0.54, `thriftrw/gen.RoundTrip/PrimitiveOptionalStruct/Streaming_Decode` 0.61, `protobuf/internal/encoding/json.Bool`
0.63, `gonum/mat.UnmarshalVecDense10` 0.64. `DecryptionSymInvalid` fails at once in both (its 20-byte key makes `aes.NewCipher` fail);
what remains is `&ReceivedMessage{}` in `Envelope.OpenSymmetric`, which gc allocates (224 B) and dyigo's escape analysis keeps on the
stack.

The seven that are slower by more than 5 %:

| Benchmark | dyigo / gc | Cause |
|---|---|---|
| `google/uuid.New` | 5.84 | **Verified:** `crypto/rand` in gc reads random bytes through the vDSO's `getrandom` (`runtime/vgetrandom_linux.go`; this kernel exports `__vdso_getrandom`), dyigo's runtime stubs `vgetrandom` out and makes a system call each time |
| `go-ethereum/crypto/ecies.GenSharedKeyP256` | 2.09 | Probably P-256 arithmetic: gc's assembly (`crypto/internal/fips140/nistec`), dyigo the portable code; not profiled |
| `IBM/sarama.ZstdMemoryConsumption/no_drain` | 1.78 | Probably klauspost/compress's zstd without its assembly (dyigo builds it with `noasm`); not profiled |
| `rcrowley/go-metrics.Histogram` | 1.36 | not examined |
| `goawk/interp.NativeFunc` | 1.36 | Probably calls of Go functions through `reflect.Value.Call` (goawk's `interp/functions.go`), slower in dyigo; it also allocates 33 % more bytes with the same number of allocations; not profiled |
| `protobuf/reflect/protoreflect.Value/Interface` | 1.09 | not examined |
| `uber-go/tally.TimerReport` | 1.06 | not examined (reads the clock) |

## Results: sweet

Raw results: [data/sweet/gc-v3.txt](data/sweet/gc-v3.txt), [data/sweet/dyigo.txt](data/sweet/dyigo.txt); benchstat:
[data/sweet/benchstat.txt](data/sweet/benchstat.txt).

| Benchmark | gc, time | dyigo, time | dyigo / gc | Peak RSS, dyigo / gc |
|---|---|---|---|---|
| BiogoIgor | 6.55 s | 10.43 s | **1.59** | 1.13 |
| BiogoKrishna | 10.79 s | 10.57 s | 0.98 (p = 0.004; gc's spread comes from one slow first run) | 1.00 |
| BleveIndexBatch100 | 2.73 s | 2.68 s | ~ (p = 0.39) | 1.30 |
| EtcdPut | 51.3 ms | 52.0 ms | ~ (spread ±136 % and ±60 %) | 1.73 |
| EtcdSTM | 143.3 ms | 141.6 ms | ~ | 1.95 |
| GopherLuaKNucleotide | 10.44 s | 9.90 s | 0.95 | 1.38 |
| MarkdownRenderXHTML | 111.6 ms | 93.1 ms | **0.83** | 1.45 |

etcd's throughput and latencies are the same within a large spread (p99 latencies vary by up to ±507 %). sweet reports dyigo's peak
virtual memory as about 64 TiB: dyigo reserves address space for the stacks of goroutines at start-up; it is not memory in use. The
average RSS of dyigo's markdown run is missing from sweet's output, so benchstat marks that set as different.

**BiogoIgor.** In a profile of one run ([data/sweet/biogo-igor-profile.txt](data/sweet/biogo-igor-profile.txt)), dyigo's binary spends
30 % of its cycles in `memmove` and 7 % in `memset` (gc's: 4 % and 7 %); the interval tree code (`biogo/store/interval.(*IntNode).adjustRanges`)
takes about the same. Copies of large values that dyigo makes and gc does not, or a different growth of slices, are candidates; call
graphs could not be recorded in this environment, so the cause is open.

**Memory.** dyigo's programs have 39 % more peak resident memory on the geometric mean, most in etcd (73 to 95 %) and markdown (45 %);
biogo-krishna, with a heap of 4 GiB, has the same. That suggests a fixed or per-goroutine overhead rather than one proportional to the
heap. Hypotheses, not measured: the runtime's own memory (stacks of goroutines are reserved per goroutine and touched pages stay
resident, design/04-runtime.md), and garbage kept alive by the conservative scan of stacks.

## What could not be compared

| Program | Reason |
|---|---|
| bent: wazero, hugo_helpers, hugo_hugolib | wazero's compiler engine is assembly (`wazevo.entrypoint`) without alternative |
| bent: minio | `dchest/siphash` assembly without alternative (it has one under the tag `appengine`, which dyigo does not set) |
| bent: ethereum_ethash, ethereum_trie | `consensys/gnark-crypto` assembly without alternative |
| sweet: tile38 | `mmcloughlin/geohash` assembly without alternative |
| sweet: esbuild | its setup (yarn under corepack) fails on this machine, for gc as well |
| sweet: go-build | measures gc's own toolchain, not the code a compiler produces |
| sweet: gvisor | needs root |
| sweet: cockroachdb | not attempted |

Details: [data/bent/build-failures.txt](data/bent/build-failures.txt), [data/sweet/build-failures.txt](data/sweet/build-failures.txt).

## Changes to dyigo made for this comparison

- Modules: the requirements in dependencies' `go.mod` files are read for the tests of their packages, by minimal version selection with
  graph pruning (before, only the main `go.mod` was read, and 20 suites failed with "no required module provides package").
- Import paths given on the command line with a trailing slash are cleaned, as `go` does (5 suites).
- The build tag `noasm` is set besides `purego` (2 suites of bent; bleve-index and etcd in sweet).
- `crypto/sha256`, `crypto/sha1`, `crypto/aes` and AES-GCM use the SHA, AES-NI and PCLMULQDQ instructions (design/o4/02).
- After the measurements: `internal/cpu.Name` returns the processor's name as gc's does, so test binaries print the same `cpu:` line
  (the data here predates it and was normalised before comparing: dyigo's binaries printed `cpu: <name> @ <MHz>`).

## Follow-up work (TODO.md)

`crypto/rand` through the vDSO's `getrandom`; P-256 without assembly; `reflect.Value.Call`; biogo-igor's `memmove`; peak memory; Go
assembly in third-party packages (design/goasm).

## Reproducing

    git clone https://github.com/golang/benchmarks target/gobench/benchmarks
    git -C target/gobench/benchmarks checkout a599e56fae8d05d394f490074de90fbc42e26cc6
    python3 analysis/perf/scripts/bent.py get       # then build, then run 6; results in target/gobench/work/results.{gc,dy}.txt
    python3 analysis/perf/scripts/bent.py build
    python3 analysis/perf/scripts/bent.py run 6
    sed -E 's/^(cpu: .*[^ ]) *@ [0-9.]+MHz *$/\1/' results.dy.txt > dy.txt     # only for builds before the cpu.Name fix
    (cd target/gobench/benchmarks/sweet && go build ./cmd/sweet && ./sweet get)
    # a GOROOT for dyigo: DYROOT/bin/go runs analysis/perf/scripts/dyigo-goroot-go.sh;
    # sweet-config.toml with <dyigo> replaced by the absolute path of this tree
    ./sweet run -count 6 -run biogo-igor,biogo-krishna,bleve-index,etcd,gopher-lua,markdown config.toml
    cat results/*/gc-v3.results > gc.txt; cat results/*/dyigo.results > dy.txt
    benchstat gc.txt dy.txt; python3 analysis/perf/scripts/summary.py gc.txt dy.txt
