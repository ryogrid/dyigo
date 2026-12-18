# FFT in pure Go: gc (GOAMD64=v3) against dyigo

`main.go` is a small FFT benchmark in pure Go, with no assembly and only the standard library. `run.sh` builds it with both
compilers, checks that the binaries compute the same thing, and times them.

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

## Method

| | |
|---|---|
| Machine | AMD Ryzen 7 5700X (Zen 3, 8 cores), Linux 6.18 (WSL2) |
| gc | go1.27.4, `GOAMD64=v3 go build` |
| dyigo `dyigo` | `dyigo build`, default target: x86-64-v3 plus AES, PCLMUL, VAES, VPCLMULQDQ, SHA and ADX, tuned for Zen 3 |
| dyigo `dyigo-v3` | `dyigo build -march=v3`: the same instruction set as gc's build |
| Runs | 7 rounds, the three binaries interleaved with their order rotated each round, each run pinned with `taskset -c 2` (under WSL2 a virtual CPU, whose SMT sibling may be busy) |
| Figure | the median of the 7 runs |

The machine was not otherwise idle, and other sessions ran at the same time. The last column gives the spread of each binary's 7
runs as (max − min)/median.

## Results

| case | gc-v3 (µs) | dyigo (µs) | dyigo-v3 (µs) | dyigo / gc-v3 | dyigo-v3 / gc-v3 | spread gc-v3 / dyigo / dyigo-v3 |
|---|---|---|---|---|---|---|
| complex128 n=2^10 | 9.9 | 8.2 | 7.9 | 0.833 | 0.801 | 2 / 2 / 4 % |
| complex128 n=2^14 | 263.7 | 222.1 | 214.3 | 0.842 | 0.813 | 3 / 3 / 3 % |
| complex128 n=2^18 | 5986.6 | 5186.1 | 5088.4 | 0.866 | 0.850 | 2 / 1 / 4 % |
| complex128 n=2^20 | 35847.2 | 31757.9 | 31167.0 | 0.886 | 0.869 | 7 / 7 / 8 % |
| split n=2^10 | 10.8 | 10.7 | 10.6 | 0.989 | 0.979 | 2 / 1 / 2 % |
| split n=2^14 | 365.4 | 363.6 | 356.2 | 0.995 | 0.975 | 6 / 7 / 2 % |
| split n=2^18 | 9631.0 | 9976.5 | 9863.1 | 1.036 | 1.024 | 15 / 16 / 6 % |
| split n=2^20 | 56365.6 | 54116.8 | 54613.9 | 0.960 | 0.969 | 19 / 6 / 7 % |
| total (s) | 4.817 | 4.525 | 4.454 | 0.939 | 0.925 | 4 / 4 / 1 % |

An earlier run, before the review, with the same order of binaries in every round, gave the same picture: `complex128` 0.80 to 0.88,
`split` 0.93 to 0.99, total 0.90 and 0.89.

## Observations

- **The whole run takes 6 to 8 % less time with dyigo** (0.94 with its default target, 0.93 with `-march=v3`). Most of the total
  is the `split` cases, where the two compilers are even.
  - The default target's extra features (AES, SHA and the like) play no part in an FFT.
  - The two dyigo builds differ by 1 to 3 %, which is at the level of the noise.
- **`complex128`: 11 to 20 % less time with dyigo at every size**, outside the spread of the runs. The disassembly of the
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
- **`split`: no clear difference** (0.96 to 1.04, within spreads of up to 19 %).
  - The butterfly loop reads the twiddle factors with a stride (`k*step`) and updates four subslices. Neither compiler vectorizes it,
    and both produce scalar code of similar speed.
- **The layouts compared.** With both compilers the interleaved layout is faster than the split one here, at every size. The split
  layout would need a loop with unit stride (for example twiddles stored per stage) to vectorize.
- **A bias in the code.** The two transforms are written differently:
  - `complex128` indexes `x[start+k+half]` and tests `inverse` inside the loop;
  - `split` reslices and multiplies by a sign.

  Both are plain textbook code. The branch inside the loop favours a compiler that unswitches loops (LLVM), by about 3 % here.

## Reproducing

```
bench/fft/run.sh                    # ROUNDS=7 CPU=2 by default; OUT=dir keeps the binaries and outputs (otherwise removed)
go run ./bench/fft -time=false      # only the checks, for comparing outputs
```
