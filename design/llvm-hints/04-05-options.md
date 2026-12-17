# L4 and L5 Options of LLVM passes, measured

Status: measured. Items 4 and 5 of "L" in TODO.md, from survey/llvm-hint-and-options (B2 and B3). Only `-enable-loop-versioning-licm` is
adopted.

## Method

Each option was given through `DYIGO_LLVM_ARGS`. goopg was built from scratch with an empty cache and compared with the build
without the option (`goopg.l3`, after L3). The measures are:
- `pgbench -S` instructions and cycles per transaction (`ipt.sh`, 6 rounds);
- TPC-H, two runs per comparison (`both.sh`).

An A/A run of TPC-H (the same binary against a copy) gave 1.01, 1.02, 1.00 and 1.00, so differences of 2 % or less are noise.

## Results

| Option | Text | Build | pgbench instructions | pgbench cycles | TPC-H |
|---|---|---|---|---|---|
| none (`goopg.l3`) | 38 989 942 | | 651 k | 1 022–1 025 k | 1 |
| L4: `-funcspec-for-literal-constant` with the three minimum savings set to 0 | 42 908 474 (+10 %) | 119 s | 650.9 k | 1 009 k | 0.98, 0.98 |
| L5: `-enable-dfa-jump-thread` | 38 990 990 | 93 s | 650.6 k | 1 024 k | 0.99, 0.98 |
| L5: `-enable-loop-versioning-licm` | 39 002 770 (+0.03 %) | 89 s | 651.2 k | 1 014 k | 0.97, 0.96, 0.97, 0.97; in reverse order 1.01, 1.02 |

(TPC-H is the time of the second binary divided by that of the first; in reverse order a value above 1 means that the option is
faster.)

## Decisions

- **L4.** Not adopted:
  - 10 % more text for a TPC-H gain within the noise.
  - LLVM's specialization reaches only `internal` functions, as the survey said. O5.11, in TIR, remains the way to specialize across
    modules.
- **DFA jump threading.** No change on goopg; not adopted.
- **LoopVersioningLICM.** Adopted.
  - It versions a loop on run-time checks that its pointers do not alias, so that LICM can hoist loads and promote stores in the
    checked version.
  - TPC-H is 2 to 4 % faster in four comparisons, beyond the A/A spread, and the text grows by 13 KB.
  - It is on by default in `Target::level` (crates/llvm/src/lib.rs). A `-enable-loop-versioning-licm` in `DYIGO_LLVM_ARGS`
    overrides it, for example `=false`.
  - ck2 passes with it.
