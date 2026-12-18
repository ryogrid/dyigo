# FFT in pure Go: gc (GOAMD64=v3) against dyigo, with C (gcc) for reference

`main.go` is a small FFT benchmark in pure Go, with no assembly and only the standard library. `c/fft.c` is the same benchmark in
C99. `run.sh` builds the Go program with both Go compilers and the C program with gcc, checks that the binaries compute the same
thing, and times them.

## The program

**Data.** A sum of three sinusoids (bins 50, 120 and n/8) plus Gaussian noise of standard deviation 0.5 in the real and imaginary
parts. It comes from `math/rand/v2`'s PCG with a fixed seed per size, so every binary transforms the same numbers.

**Transforms.** Two iterative radix-2 Cooley–Tukey FFTs, both with a precomputed bit-reversal table and twiddle factors:

| Name | Data layout | Butterfly |
|---|---|---|
| `complex128` | interleaved: `[]complex128` | complex arithmetic (`a+b*w`, `a-b*w`) |
| `split` | separate `[]float64` slices for the real and imaginary parts | scalar arithmetic on subslices |

**Sizes.** 2^10, 2^14, 2^18 and 2^20 points:
- 2^10 (16 KB of `complex128`) fits in L1;
- 2^14 (256 KB) fits in L2;
- 2^18 and 2^20 (4 and 16 MB, plus half as much again in twiddles) fit in the 32 MB L3 of the test machine. None of the sizes runs
  from main memory.

**Timing.** Pairs of a forward and an inverse transform followed by a scaling by 1/n, repeated 20 000, 1 000, 40 and 8 times.
- **What is reported.** The time per transform (half of a pair, scaling included) and the total.
- **Keeping the work.** The energy of the data after the timed loops is printed with the total, so that the loops cannot be
  optimized away.
- **Timer resolution** is not a concern: each timed region takes at least 0.4 s.

**Checks** (untimed):
- the round-trip error `max |ifft(fft(x))/n − x|`;
- Parseval's theorem (relative difference of the energies);
- the six strongest bins;
- a weighted checksum of the magnitudes.

The program fails if either error exceeds 1e-9. `run.sh` requires the output text of all binaries, without the round-trip errors, to
be the same. This is an exact match of printed digits; if FMA placement changed the last printed digit of a Parseval error or a
checksum, it would report a difference that is not a bug.

**Floating point.** The round-trip errors differ in their last digit between gc and dyigo, at about 2e-15. Both compilers fuse
multiplies and adds into FMA instructions on v3, which Go's specification allows, but at different places. The spectra agree.

### The C version

`c/fft.c` follows `main.go` line by line:
- **The same computation.** The algorithms, signal, sizes, repetitions, checks and output format (including `-time=false`) are the
  same. The two transforms use C99 `double complex` and plain `double` arrays.
- **The noise.** It comes from splitmix64 and Box–Muller instead of Go's PCG and ziggurat. The samples are therefore different
  numbers from the same distribution: the strongest bins are the same, but the checksums are not, and C prints none. An FFT does no
  data-dependent work, so this does not affect the times.
- **What C does not have.** Bounds checks and preemption checks. As in C generally, nothing stops an out-of-range index.
- **Two differences in cost**, in opposite directions:
  - **The scaling by 1/n.** C multiplies by a `double`. The Go program multiplies by `complex(1/n, 0)`, a full complex multiply,
    since without fast-math the zero imaginary part cannot be folded away. This favours C slightly; it is O(n) work per
    repetition against the transforms' O(n log n).
  - **The complex multiply.** gcc follows C's Annex G for `double complex`: each multiply checks the result for NaN (`vucomisd`,
    `jp`) and would call `__muldc3`. Go has no such rule. This favours Go: with `-fcx-limited-range`, which drops the check and
    matches Go's semantics, gcc's `complex128` times were 3 to 9 % lower in a short check.

It is compiled with gcc 13.3 at `-O2 -march=x86-64-v3` and `-O3 -march=x86-64-v3`, with no fast-math. GCC contracts multiplies and
adds into FMAs by default, as the Go compilers do. `run.sh` requires its strongest bins to match the Go program's.

## Method

| | |
|---|---|
| Machine | AMD Ryzen 7 5700X (Zen 3, 8 cores), Linux 6.18 (WSL2) |
| gc | go1.27.4, `GOAMD64=v3 go build` |
| dyigo `dyigo` | `dyigo build`, default target: x86-64-v3 plus AES, PCLMUL, VAES, VPCLMULQDQ, SHA and ADX, tuned for Zen 3 |
| dyigo `dyigo-v3` | `dyigo build -march=v3`: the same instruction set as gc's build |
| gcc `gcc-O2-v3`, `gcc-O3-v3` | gcc 13.3.0, `-O2` or `-O3`, `-march=x86-64-v3`, `-lm` (with `CC=...`, `run.sh` uses another C compiler under the same names) |
| Runs | 7 rounds, the binaries (three Go, two C) interleaved with their order rotated each round, each run pinned with `taskset -c 2` (under WSL2 a virtual CPU, whose SMT sibling may be busy) |
| Figure | the median of the 7 runs |

The machine was not otherwise idle, and other sessions ran at the same time. The last column gives the spread of each binary's 7
runs as (max − min)/median.

## Results

All five binaries were measured in the same session (`run.sh` as committed: 7 rounds, the order rotated each round). Ratios are
times relative to gc's, so lower is faster.

| case | gc-v3 (µs) | dyigo (µs) | dyigo-v3 (µs) | gcc-O2-v3 (µs) | gcc-O3-v3 (µs) | dyigo / gc-v3 | dyigo-v3 / gc-v3 | gcc-O2-v3 / gc-v3 | gcc-O3-v3 / gc-v3 | spread gc-v3 / dyigo / dyigo-v3 / gcc-O2-v3 / gcc-O3-v3 |
|---|---|---|---|---|---|---|---|---|---|---|
| complex128 n=2^10 | 9.9 | 8.1 | 7.8 | 5.6 | 5.9 | 0.818 | 0.782 | 0.567 | 0.599 | 8 / 2 / 6 / 4 / 5 % |
| complex128 n=2^14 | 264.4 | 221.1 | 218.2 | 181.5 | 190.3 | 0.836 | 0.825 | 0.686 | 0.720 | 6 / 5 / 6 / 4 / 7 % |
| complex128 n=2^18 | 5884.1 | 5133.0 | 5075.8 | 4569.3 | 4657.4 | 0.872 | 0.863 | 0.777 | 0.792 | 7 / 3 / 4 / 10 / 6 % |
| complex128 n=2^20 | 36583.3 | 31510.7 | 30841.7 | 28858.8 | 28595.3 | 0.861 | 0.843 | 0.789 | 0.782 | 11 / 16 / 13 / 5 / 10 % |
| split n=2^10 | 10.9 | 10.7 | 10.6 | 6.7 | 6.5 | 0.980 | 0.969 | 0.615 | 0.599 | 6 / 5 / 2 / 8 / 7 % |
| split n=2^14 | 363.8 | 358.8 | 367.2 | 240.7 | 230.8 | 0.986 | 1.009 | 0.662 | 0.634 | 5 / 15 / 15 / 4 / 9 % |
| split n=2^18 | 10106.4 | 9672.3 | 9832.3 | 6573.5 | 6468.0 | 0.957 | 0.973 | 0.650 | 0.640 | 12 / 7 / 17 / 7 / 13 % |
| split n=2^20 | 56345.3 | 52691.1 | 54398.9 | 39032.7 | 39514.8 | 0.935 | 0.965 | 0.693 | 0.701 | 9 / 7 / 10 / 5 / 9 % |
| total (s) | 4.845 | 4.441 | 4.424 | 3.331 | 3.323 | 0.917 | 0.913 | 0.687 | 0.686 | 4 / 5 / 4 / 3 / 5 % |

Two earlier runs of the Go binaries alone gave the same picture:

| Run | `complex128` | `split` | total |
|---|---|---|---|
| Before the review (same order every round) | 0.80 to 0.88 | 0.93 to 0.99 | 0.90 and 0.89 |
| After it | 0.80 to 0.89 | 0.96 to 1.04 | 0.94 and 0.93 |

## Observations

- **The whole run takes 6 to 9 % less time with dyigo than with gc** (0.92 and 0.91 in the run with C, 0.94 and 0.93 in the run
  before). Most of the total is the `split` cases, where the two Go compilers are even.
  - The default target's extra features (AES, SHA and the like) play no part in an FFT.
  - The two dyigo builds differ by 1 to 3 %, which is at the level of the noise.
- **`complex128`: 11 to 22 % less time with dyigo at every size.** At 2^10 to 2^18 the gain is outside the spread of the runs; at
  2^20, with spreads of 11 to 16 %, it is less certain. The disassembly of the
  butterfly loop shows where the difference comes from:
  - **dyigo (LLVM):**
    - **Unswitching.** The loop is unswitched on `inverse`, so the branch leaves the loop.
    - **The complex multiply.** It uses 128-bit vector instructions on the (real, imaginary) pair (`vmovddup`, `vmulpd`,
      `vaddsubpd`) or FMAs.
    - **What it does not save.** It keeps the three bounds checks per iteration, and adds a stack-guard poll per iteration.
  - **gc:** the complex multiply is a scalar sequence (three `mulsd`, a `subsd`, a `vfmadd231sd`) with several register copies.
    It tests `inverse` in every iteration and also has three bounds checks.
  - **What explains the gap.** Inlining does not: the transform is inlined into the closure that calls it, which is still called once
    per transform. AVX2 does not either: the transform has no `ymm` instruction in either binary; dyigo uses `ymm` only in the loops
    that copy and scale the data. Hoisting the branch out of the loop by hand made gc's build about 3 % faster, so most of the gap is
    the code for the complex multiply.
- **`split`: no clear difference between the Go compilers** (0.94 to 1.04 over both runs, within spreads of up to 19 %).
  - The butterfly loop reads the twiddle factors with a stride (`k*step`) and updates four subslices. Neither compiler vectorizes it,
    and both produce scalar code of similar speed.
- **The layouts compared.** With both compilers the interleaved layout is faster than the split one here, at every size. The split
  layout would need a loop with unit stride (for example twiddles stored per stage) to vectorize.
- **A bias in the code.** The two transforms are written differently:
  - `complex128` indexes `x[start+k+half]` and tests `inverse` inside the loop;
  - `split` reslices and multiplies by a sign.

  Both are plain textbook code. The branch inside the loop favours a compiler that unswitches loops (LLVM), by about 3 % here.

## C compared with Go

"Less time" below is relative: 43 % less time means 1.76 times as fast.

### Over the whole run

gcc's binaries take 31 % less time than gc's, and about 25 % less than dyigo's. `-O2` and `-O3` are even: 0.687 and 0.686 of gc's
time.

**Vectorization.** gcc does not vectorize the butterfly loops across iterations either. There is no `ymm` in `transform` or
`transform_split`, nor in the `transform.constprop.*` clones that `-O3` makes for the two values of `inverse`. Like dyigo, it uses
128-bit packed instructions (`vaddpd`, `vsubpd`, `vfmaddsub132pd`) on the two halves of a complex number.

### `complex128`

C takes 21 to 43 % less time than gc and 8 to 31 % less than dyigo, most at the small sizes, which are compute-bound. At 2^20 C
and dyigo differ by 6 to 9 %.

**gcc wins despite two handicaps:**
- the NaN check of Annex G on every multiply;
- at `-O2`, the `inverse` test in every iteration.

**dyigo's loop instead pays for:**
- three bounds checks;
- a stack-guard poll;
- an `imul` for `k*step`.

gcc keeps the twiddle pointer and its stride in registers and steps the pointer by addition.

### `split`

C takes 30 to 40 % less time than gc and 25 to 39 % less than dyigo. The inner loop of `TransformSplit` in dyigo's binary has four
costs per iteration that gcc's loop does not have:
1. **Aliasing.** Each iteration reloads the slice headers `p.wre` and `p.wim` (pointers and lengths) from the `Plan` struct. As far
   as LLVM knows, the stores to `re` and `im` might change the struct, because Go code gives LLVM no type-based alias information
   (see survey/llvm-hint-and-options, A7).
   - **In C**, the strict aliasing rule lets gcc keep the twiddle pointers in registers: a store of a `double` cannot change a
     `double *`.
   - **Without the rule** (`-fno-strict-aliasing`), gcc reloads them in the inner loop, and its `split` times grew by about 5 to
     10 % in short checks. That measurement is noisy.
2. **Bounds checks.** Three per iteration: twice `k*step` against the twiddle slices, and once `k` against `br`. `br` is a
   different subslice from the one the loop ranges over.
3. **An `imul`** for `k*step` in every iteration, where gcc adds a stride to a pointer.
4. **A preemption check:** one stack-guard compare per iteration, which keeps goroutines preemptible in loops without calls.

The arithmetic itself is the same in both: four multiplies plus the one by the sign, two of them fused with an add (FMA), and four
adds or subtracts.

### What this suggests for Go code (not measured)

Copying the twiddle slices to local variables before the loop would remove the reloads for either Go compiler. Walking the twiddles
with a per-stage table of unit stride would remove the `imul` and could let the index be proven in range. This benchmark keeps the
plain form, which is what such code usually looks like.

## Reproducing

```
bench/fft/run.sh                    # ROUNDS=7 CPU=2 by default; OUT=dir keeps the binaries and outputs (otherwise removed); CC=gcc
go run ./bench/fft -time=false      # only the checks, for comparing outputs
```
