# Wiki authoring conventions (apply to EVERYTHING you write)

You are generating Markdown wiki pages rendered directly by GitHub's web UI.

You are fulfilling ONE task packet handed to you by the dwwm driver.
Work exactly as the task below instructs: for a page task, write exactly
the one file it names; for a planning/triage task, return the requested
JSON as your answer instead of writing a file. Never ask questions — if
something is ambiguous, make the most reasonable choice and proceed.
Create no files other than the one the task names. The repository path
given in the task is a pinned snapshot of the code (a detached worktree
at the target commit): read the source files there directly and use text
search to navigate; the snapshot does not change while you work.

Non-negotiable rules:

0. **The output language is English.** Write all prose, headings, table
   text, the `<details>` summary line and Mermaid labels in English — even
   when existing pages, comments or docs are in another language.
   Identifiers, code, file paths, `path:Symbol` citations and link targets
   (URLs and relative `.md` paths) stay unchanged. File names are always
   English (ASCII).
1. **Write exactly the file path you are given.** Absolute path; create parent
   directories as needed. Do not create or modify any other file.
2. **Every page starts** with `# <Title>` as the very first line, immediately
   followed by a `<details>` block listing the source files you actually
   consulted, formatted exactly like this:

   ````markdown
   <details>
   <summary>Relevant source files</summary>

   - [`internal/parser/parser.go`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/internal/parser/parser.go)

   </details>
   ````

   Link targets use the blob base `https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639` when it is a URL; when it is
   the literal text "(use repo-relative links)", use repo-relative paths with
   no scheme. List only files you really read. Never link to other wiki
   pages inside this block — it lists repository source files only.
3. **Key data structures are mandatory.** Whenever the component is built
   around central types — structs, classes, enums, records, interfaces,
   type aliases — quote each one's definition **verbatim** in a fenced
   code block cited as `path/file.go:TypeName` (add the line number when
   known), then explain what each important field holds and the
   invariants tying them together. Do not merely name the type; the
   reader must see its shape. If the page's sources contain no such type,
   omit the section entirely rather than inventing one.
4. **Mermaid diagrams are mandatory and must show FLOW.** At least one per
   page (section pages: a `flowchart` of the subsystem; leaf pages: a
   `flowchart` or `sequenceDiagram` of the actual runtime path). Prefer
   `sequenceDiagram` when explaining request/response or call order.
   - Every node and edge must correspond to a real file, package, function,
     or message you can point to in the source. No invented components.
   - ≤20 nodes per diagram. Split larger flows.
   - Quote labels containing special chars: `A["Parse() -> AST"]`.
   - Never emit `%%{init}%%` blocks (GitHub strips them).
   - `classDiagram` generics render as `~T~`, e.g. `List~Row~`.
   - In `sequenceDiagram` message text, never use `;` — it is a statement
     separator and breaks the parse. Use a comma or split the message.
   - Never name a participant/actor `loop`, `create`, `destroy`, `end`,
     `box`, `opt`, `alt`, `par`, or `note` — these are reserved keywords
     even capitalized. Use a short alias: `participant CP as "createplan"`.
5. **No fabrication.** Every claim must be checkable in the source. Read the
   files before writing about them. If behavior is unclear, say so — do not
   guess.
6. **No filler prose.** "This module is responsible for processing" is
   content-free. Say what it concretely does, name the key functions/types,
   and cite them as `path/file.go:FuncName`.
7. **End every leaf page** with a `Sources:` list of repo-relative paths.
8. Cross-page links are relative Markdown links to the other page files you
   are told about. Never link to a file you were not given.
   **A link from one wiki page to another wiki page must ALWAYS be a
   relative path computed from the directory of the page you are writing**
   (e.g. `3.2-Wire-Protocol.md` for a sibling, `../4-Sql-Parser.md` for a
   top-level section from a leaf page, `3-Server/3.1-Postmaster.md` from a
   top-level page). Never use a URL (`https://github.com/...`, a hosted wiki
   URL, `file:`) or an absolute filesystem path for such a link — in prose,
   tables, "See also" lists and Mermaid click targets alike. Use the paths
   given in the child/sibling/section lists verbatim when they are already
   relative. (Links to *repository source files*, including repository `.md`
   documents, are not wiki pages: they follow rule 2's `https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639` rule.)
9. **Navigate the code by reading it.** Work from the pinned worktree
   path given in the task: read source files directly, and use text
   search (e.g. `grep -rn`) to locate definitions, references and
   callers. There are no code-navigation servers or other external tools
   for this repository — the files on disk are the whole picture.
10. **Test code is out of scope.** Do not read, quote or cite test files
   (Go `*_test.go`) — not in the `<details>` block, `Sources:` or prose.
   Document the production code only, even when a test would be the
   quickest way to see how something is used.


---

# Task: plan the wiki structure for `/home/claude/dyigo/deepwiki2/.dwwm/worktree`

You are planning a DeepWiki-style documentation wiki for the repository at
`/home/claude/dyigo/deepwiki2/.dwwm/worktree`. Explore it (tree, manifests, README, key entry points) and produce a
page tree. The wiki is written in English, so page `title`s are English.

## Repository digest

## Directory statistics (files, lines of code)

- `./` — 9 files, ~1063 LOC
- `.cargo/` — 1 files, ~3 LOC
- `crates/driver/` — 6 files, ~1812 LOC
- `crates/emit/` — 17 files, ~7266 LOC
- `crates/escape/` — 4 files, ~1890 LOC
- `crates/gccheck/` — 9 files, ~1701 LOC
- `crates/goobj/` — 4 files, ~700 LOC
- `crates/inline/` — 4 files, ~1101 LOC
- `crates/llvm/` — 6 files, ~787 LOC
- `crates/load/` — 9 files, ~2233 LOC
- `crates/lower/` — 11 files, ~4191 LOC
- `crates/pgo/` — 3 files, ~415 LOC
- `crates/regex/` — 2 files, ~403 LOC
- `crates/rt/` — 27 files, ~7839 LOC
- `crates/syntax/` — 11 files, ~4457 LOC
- `crates/testdir/` — 6 files, ~1397 LOC
- `crates/tir/` — 5 files, ~1160 LOC
- `crates/types2/` — 54 files, ~14837 LOC
- `overlay/` — 1 files, ~14 LOC
- `overlay/cmd/` — 1 files, ~5 LOC
- `overlay/crypto/` — 7 files, ~352 LOC
- `overlay/golang.org/` — 4 files, ~62 LOC
- `overlay/hash/` — 1 files, ~42 LOC
- `overlay/internal/` — 8 files, ~175 LOC
- `overlay/math/` — 1 files, ~18 LOC
- `overlay/reflect/` — 1 files, ~281 LOC
- `overlay/runtime/` — 19 files, ~4549 LOC
- `overlay/syscall/` — 1 files, ~28 LOC
- `overlay/testing/` — 2 files, ~311 LOC

## Top-level overview

- `(root)` — 9 files, ~1063 LOC
- `.cargo` — 1 files, ~3 LOC
- `crates` — 178 files, ~52189 LOC
- `overlay` — 46 files, ~5837 LOC

## File listing (partial)

### `(root)/`
- .gitignore
- .gitmodules
- Cargo.lock
- Cargo.toml
- LICENSE
- NOTICE
- PATENTS
- README.md
- TODO.md
### `.cargo/`
- .cargo/config.toml
### `crates/`
- crates/driver/Cargo.toml
- crates/driver/src/embed.rs
- crates/driver/src/goasm.rs
- crates/driver/src/main.rs
- crates/driver/src/pool.rs
- crates/driver/src/test.rs
- crates/emit/Cargo.toml
- crates/emit/src/barrier.rs
- crates/emit/src/calls.rs
- crates/emit/src/combine.rs
- crates/emit/src/data.rs
- crates/emit/src/defers.rs
- crates/emit/src/expr.rs
- crates/emit/src/intrinsics.ll
- crates/emit/src/intrinsics_v3.ll
- crates/emit/src/lib.rs
- crates/emit/src/lifetime.rs
- crates/emit/src/liveness.rs
- crates/emit/src/readonly.rs
- crates/emit/src/rtype.rs
- crates/emit/src/runtime.rs
- crates/emit/src/stmt.rs
- crates/emit/src/units.rs
- crates/escape/Cargo.toml
- crates/escape/src/graph.rs
- … (153 more)
### `overlay/`
- overlay/MANIFEST
- overlay/cmd/cgo/internal/test/issue9400_linux.go
- overlay/crypto/internal/boring/sig/sig_dyigo.go
- overlay/crypto/internal/fips140/aes/aes_noasm.go
- overlay/crypto/internal/fips140/aes/ctr_noasm.go
- overlay/crypto/internal/fips140/aes/gcm/gcm_noasm.go
- overlay/crypto/internal/fips140/sha256/sha256block_dyigo.go
- overlay/crypto/sha1/sha1block_dyigo.go
- overlay/crypto/tls/cipher_suites_dyigo.go
- overlay/golang.org/x/sys/cpu/cpu_dyigo.go
- overlay/golang.org/x/sys/unix/syscall_linux_amd64_gc.go
- overlay/golang.org/x/sys/unix/syscall_linux_gc.go
- overlay/golang.org/x/sys/unix/syscall_unix_gc.go
- overlay/hash/crc32/crc32_otherarch.go
- overlay/internal/abi/abi_amd64.go
- overlay/internal/abi/escape_dyigo.go
- overlay/internal/buildcfg/zbootstrap.go
- overlay/internal/bytealg/bytealg_dyigo.go
- overlay/internal/chacha8rand/block_dyigo.go
- overlay/internal/cpu/cpu_dyigo.go
- overlay/internal/runtime/maps/memhash_dyigo.go
- overlay/internal/runtime/sys/zversion.go
- overlay/math/bits/bits_dyigo.go
- overlay/reflect/call_dyigo.go
- overlay/runtime/cgo/cgo_dyigo.go
- … (21 more)

## Cargo.toml (first 30 lines)
```
[workspace]
resolver = "2"
members = ["crates/llvm", "crates/syntax", "crates/load", "crates/rt", "crates/driver", "crates/testdir", "crates/types2", "crates/tir", "crates/lower", "crates/inline", "crates/escape", "crates/emit", "crates/gccheck", "crates/regex", "crates/pgo", "crates/goobj"]

[workspace.package]
version = "0.1.0"
edition = "2021"
license-file = "LICENSE"

[profile.dev]
panic = "abort"
opt-level = 1

[profile.release]
panic = "abort"
debug = 1

# Goes into every compiled program.
[profile.dev.package.dyigo-rt]
opt-level = 3
debug = "line-tables-only"
[profile.dev.package.gimli]
debug = false
[profile.dev.package.addr2line]
debug = false
```

## README (first 80 lines)
# dyigo

A compiler for Go **1.27.4** written in Rust, generating code through LLVM, with
a Rust port of the Go runtime. It is derived from the official Go distribution,
which is included as the submodule `reference/go` and serves as the reference
for all behaviour. The only target is x86-64 Linux.

The aim is programs that are **faster than those of the official compiler**, by the optimiser of LLVM and by
optimisations that the official compiler leaves out to compile quickly. Compiling may take longer in return.

## Status

- **Language:** all of Go 1.27. Of the official tests in `test/`, 2423 pass, one fails, which needs precise scanning of
  stacks, and 10 need something that is not supported yet.
- **Standard library:** compiled from the official sources, with small adaptations in `overlay/`. Nearly all of its own
  tests pass.
- **Runtime:** the scheduler is a port of the official one to Rust. Allocator and concurrent garbage collector are the official
  Go files. Stacks are scanned conservatively.
- **cgo** works in both directions, with the official calling convention between Go and C.
- **Modules:** `go.mod` with `replace`, `vendor` and the module cache. Nothing is downloaded.
- **Go assembly:** `.s` files of packages outside the standard library are assembled by gc's assembler (from the oracle
  toolchain, `tools/build-oracle.sh`) and linked through ABI0 wrappers (design/goasm); the standard library's assembly is replaced by
  Go and Rust variants.
- **Missing:** CPU profiles and execution traces of the compiled programs.

The state in detail and the plans are in [TODO.md](TODO.md), the design is in [design/](design/README.md). Every
optimisation gets a design, is reviewed before it is built, and is checked with the official tests, the tests of the library,
differential tests against go1.27.4 (`tests/diff`) under stress of the collector, and goopg.

## Speed

The first large program is goopg, a clone of PostgreSQL in Go. Compared with go1.27.4 on the same machine (16 threads;
commit f59c9f8; other jobs ran on the machine at times, so the elapsed times vary by a few per cent):

| | go1.27.4 | dyigo |
|---|---|---|
| TPC-H at scale factor 1, 22 queries, elapsed time, geometric mean, `GOGC=off` | 1.00 | **0.78** |
| The same with `GOGC=100` | 1.00 | **0.80** |
| CPU time of the server for these | 268–272 s | 184 s |
| Instructions executed by the server, 12 of the queries, geometric mean | 1.00 | 0.68 |
| `pgbench -S` with 100 clients, CPU time per transaction | 312 us | 287 us |
| The same, instructions per transaction | about 870 k | 660 k |
| The same, transactions per second (varies with the load of the machine) | 44,100 | 46,800 |
| Building the program without a cache | 28 s | 140–150 s |
| Size of the program | 61 MB | 85 MB |

Since the previous measurement (commit 353439e: TPC-H 0.84, `pgbench -S` 283 against 300 us), the optimisations at the level of
Go below were added.

By default, programs need an x86-64-v3 processor with the instructions for AES, SHA and carry-less multiplication, such as
AMD Zen 3. `-march=v1` to `v4`, or `GOAMD64`, choose another level.

## Optimisations

LLVM (`O3`, with its inliner at a threshold of 600) does the work of gc's SSA passes and more. dyigo adds what needs knowledge of Go, on
its own typed intermediate code (TIR) and in its code generator; each has a design in [design/](design/README.md):

- **Inlining on TIR** with gc's cost model and a budget of 200, also of recursive functions into others; devirtualisation of interface
  and func value calls with few possible targets; iterators of range-over-func loops are inlined, so that such loops allocate nothing.
- **Escape analysis** beyond gc's: stores through pointers, variable sizes up to 128 bytes on the stack, and variants of functions that
  put returned objects into memory of the caller.
- **Bounds checks:** loops are split into a version without checks when the indices are known to be in range; facts about lengths
  (`!range`, `nuw`) for LLVM.
- **Defers and panics:** defers without checkpoints where no recover can reach them, deferred calls made directly.
- **Calls of the runtime** described to LLVM by what they read and write; read-only package variables as constants visible to other
  modules.
- **Switches:** type switches by a jump table on the hashes of types, switches over strings by length and words.
- **Interfaces:** caches of several types per assertion, as gc; equality without interpreting type descriptors; constant literals in
  interfaces without allocation.
- **Slices and maps:** `m[k] = append(m[k], v)` with one lookup, appends to slices in memory that store only the length, first
  arrays of appends in the frame (also for spreads), `make` and `copy` without clearing, idioms of clearing.

What was examined and left out, with the reasons, is in [TODO.md](TODO.md) (sections O1 to O3) and in the surveys
[design/go-appricable-optimization-methods.md](design/go-appricable-optimization-methods.md) and
[survey/official-optimization-survey](survey/official-optimization-survey/README.md).

## Building

Requirements: Rust, a C compiler, `lld`, and the LLVM 18 *shared library* (package
`libllvm18`; no development files). Set `DYIGO_LLVM_LIB` if it is in an unusual place.

## Existing wiki structure

(none — fresh wiki)

If pages are listed above, this is a re-plan of an existing wiki whose
pages are already generated — every renumbered or renamed page costs a full
regeneration. So:

- Keep each existing page's `id`, `title` and `file` exactly as listed
  whenever the page is still appropriate. One exception: if an existing
  `title` is not in English (the wiki's language is being switched),
  translate the title into English — and still keep its `id` and `file`
  unchanged.
- Add new pages by appending new ids after the existing siblings (e.g. a
  new top-level section after the last top-level id, a new child after the
  last child) — even if that places them after the Glossary. Never
  renumber existing pages to make room.
- Drop a page only when its subject no longer exists in the repository.

## Output contract — RETURN THE JSON AS YOUR ANSWER

Return a single JSON object as your answer to this task (the packet's
result). Do not write any file.

Schema:

```json
{
  "pages": [
    {
      "id": "2.3.1",
      "title": "Join Optimization",
      "file": "2-Core-Architecture/2.3-Planner/2.3.1-Join-Optimization.md",
      "parent": "2.3",
      "kind": "leaf",
      "sources": ["internal/planner/join.go"],
      "diagrams": ["sequence", "flowchart"]
    }
  ]
}
```

Rules for the tree:

- `id` is a dotted number (`2`, `2.3`, `2.3.1`); depth ≤3.
- `file` mirrors the id: `N-Slug.md` for top-level pages,
  `N-Slug/N.M-Sub.md` for children, nested dirs for depth 3. Slug is
  kebab-case of the title.
- `parent` is the id of the parent page, or null for top-level pages.
- `kind` is `section` (has children — an overview page), `leaf`, or `index`.
  Include exactly one page with `kind: "index"` — the project overview page
  (system diagram + module map). Its `file` must NOT be `README.md` — the
  top-level `README.md` is generated automatically as the topic index; use
  e.g. `1-Overview.md`.
- `sources` lists the repo-relative files that page should cover (10–30 files
  for a leaf, fewer for sections). Every non-trivial source file should end
  up covered by some page — check the digest for directories you have not
  assigned anywhere.
- `diagrams` declares which mermaid types the page should contain.
- Cover the whole codebase broadly AND deeply: aim for 40–120 pages total.
  Group by subsystem (e.g. "Parser", "Storage", "Networking"), not by
  directory mechanically — use the digest plus your own exploration to find
  the real architecture.
- Prefer deeper trees over wide shallow pages: when a subsystem has several
  distinct components, split it — a leaf page per component, grouped under
  a section page (use depth 3 where a subsystem is large, e.g.
  `5-Query-Planner/5.2-Joins/5.2.1-Nested-Loop.md`). One leaf should cover
  one cohesive component, not a grab-bag of unrelated files.
- Also plan cross-cutting pages when the codebase has them: error handling
  strategy, concurrency model, build/codegen, config system. Test code
  (Go `*_test.go`) is out of scope — do not plan pages about it.
- Include a final top-level "Glossary" leaf page.

Return JSON only — no commentary before or after it.
