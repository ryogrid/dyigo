# L2 Tail duplication threshold of block placement

Status: measured, not adopted. Item 2 of "L" in TODO.md, from survey/llvm-hint-and-options (B1).

The survey's review found that, on real dyigo modules, code generation level 3 (Aggressive) differs from level 2 only in the threshold
of tail duplication in block placement: 4 instead of 2. That can be tried without changing code:
`DYIGO_LLVM_ARGS=-tail-dup-placement-threshold=4`.

## Measured on goopg

| | Level 2 (now) | Threshold 4 |
|---|---|---|
| Text | 39 002 130 bytes | 39 434 354 bytes (+1.1 %) |
| `pgbench -S` instructions per transaction | 656.5 k | 659.1 k |
| `pgbench -S` cycles per transaction | 974 k | 999 k (+2.5 %, within the noise of about 4 %) |
| TPC-H geometric mean (two runs) | 1 | 0.99 and 1.00 |

**Decision.** No gain, and larger code. dyigo keeps level 2 and the default threshold.
