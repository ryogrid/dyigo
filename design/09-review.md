# 09. Review record

Two agents reviewed the first version of these documents independently, one for
the compiler (C) and one for the runtime and cgo (R). Both tested claims against
`libLLVM.so.18.1` and the go1.27.4 sources. Findings reported by both are merged.

| # | Severity | Finding | Resolution |
|---|---|---|---|
| C1 C2 R2 | blocker | `recover` by return address fails with tail calls, thunks, `musttail` mismatches and split stacks | Callee handshake (D8, 03) |
| C3 R5 | blocker | Result slots are promoted despite `returns_twice`; unnamed results are affected too | Volatile result slots plus regression test (03) |
| C4 | blocker | `reflect` cannot be compiled unmodified | Wrapper tables and patched call paths (03, 06) |
| R1 | blocker | Asynchronous preemption is unsafe in LLVM code | Cooperative polls (04, R9) |
| R3 R13 C9 | blocker | Split stacks: forced slow path when calling Rust or C, no check with GNU ld | Replaced by reserved contiguous stacks (D5, 04) |
| C6 R6 | major | `null_pointer_is_valid` does not preserve nil panics | Explicit checks only (R3, 03) |
| R4 | major | LLVM caches TLS addresses across thread switches | Opaque `getg` (R10, 04) |
| R7 | major | Pointer atomics, bulk copies and Rust writes bypass the write barrier | Listed as separate barrier paths (04, 06) |
| R8 | major | cgo frame omitted results and `errno` | Fixed (05) |
| R9 | major | Deadlock, `EINTR` and races in the prototype stop-the-world | Redesigned (04) |
| R10 | major | Roots omitted vector registers, red zone and Rust memory | Roots section (04) |
| R11 | major | M3 needs timers, poller and finalizers not planned until M5/M6 | Added to M3 (04, 08) |
| R12 | major | Undefined state between scheduler and GC ports | Root interface opens M5 (04, 08) |
| C5 | major | Descriptor offsets cannot be relative to a module base | Relative to the descriptor (03) |
| C7 | major | Interned identity conflicts with types2 | Structural identity in M2 (02) |
| C8 | major | Export data and tool protocol missing | Added (01, 08) |
| C10 | major | PC-line table had no mechanism, scheduled late | Built after linking, in M3 (03, 08) |
| C11 | major | Static initialisation missing | TIR pass in M2 (01, 08) |
| C12 | major | Wrong stdlib order, coroutines and group 6 unscheduled | Generated order; M3 and M4 (06, 08) |
| C13 | minor | `defer` in range-over-func | Specified (03) |
| C14 | minor | Missing suites and thresholds | Added (07, 08) |
| C15 | minor | Object cache milestone contradictory; `nest` rule unstated | M3; every address-taken function declares it (03, 08) |
| R14 | minor | cgo contract omissions, wrong bootstrap claim | Added (05) |

Not adopted: porting gc's frame-walking rule for `recover` (R2). The handshake needs
neither frame pointers nor marked sections and gives the same answers; if
`test/recover*.go` shows otherwise, the walk is the fallback.

After the review the target was narrowed to x86-64 Linux, so the arm64 part of C9
no longer applies. Reserved stacks remain the choice for the other reasons.
