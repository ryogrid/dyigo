# dyigo design documents

dyigo is a Go compiler and runtime written in Rust that generates code through
LLVM. It is a derivative work of the official Go distribution, pinned to
**go1.27.4** (`reference/go`, a git submodule). That tree is the *oracle*: when
these documents and the oracle disagree about observable behaviour, the oracle
is right and the document has a bug.

| Document | Contents |
|---|---|
| [00-overview.md](00-overview.md) | Goals, non-goals, decision log, risk register |
| [01-architecture.md](01-architecture.md) | Pipeline, crates, build driver |
| [02-frontend.md](02-frontend.md) | Syntax, type checking, generics, constants |
| [03-codegen.md](03-codegen.md) | Lowering to LLVM IR, data layout, Go semantics LLVM does not share |
| [04-runtime.md](04-runtime.md) | Goroutines, GC, panics: prototype and the port of the real engine |
| [05-cgo-abi.md](05-cgo-abi.md) | cgo contract and C ABI compatibility |
| [06-stdlib.md](06-stdlib.md) | Compiling the official standard library |
| [07-testing.md](07-testing.md) | Conformance testing against the oracle's suites |
| [08-roadmap.md](08-roadmap.md) | Milestones, exit criteria, way of working |
| [09-review.md](09-review.md) | Agent review findings and how each was resolved |

Task-level progress is tracked in [`../TODO.md`](../TODO.md).
