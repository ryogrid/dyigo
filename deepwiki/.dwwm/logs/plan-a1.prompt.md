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

   - [`internal/parser/parser.go`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/internal/parser/parser.go)

   </details>
   ````

   Link targets use the blob base `https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31` when it is a URL; when it is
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
   documents, are not wiki pages: they follow rule 2's `https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31` rule.)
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

# Task: plan the wiki structure for `/home/hatch/workspace/dyigo-wiki/deepwiki/.dwwm/worktree`

You are planning a DeepWiki-style documentation wiki for the repository at
`/home/hatch/workspace/dyigo-wiki/deepwiki/.dwwm/worktree`. Explore it (tree, manifests, README, key entry points) and produce a
page tree. The wiki is written in English, so page `title`s are English.

## Repository digest

## Directory statistics (files, lines of code)

- `./` — 9 files, ~808 LOC
- `.cargo/` — 1 files, ~3 LOC
- `.github/workflows/` — 1 files, ~29 LOC
- `crates/driver/` — 7 files, ~1648 LOC
- `crates/emit/` — 15 files, ~6338 LOC
- `crates/escape/` — 3 files, ~1294 LOC
- `crates/gccheck/` — 10 files, ~1787 LOC
- `crates/inline/` — 3 files, ~827 LOC
- `crates/llvm/` — 5 files, ~725 LOC
- `crates/load/` — 10 files, ~2305 LOC
- `crates/lower/` — 11 files, ~3865 LOC
- `crates/pgo/` — 3 files, ~415 LOC
- `crates/regex/` — 2 files, ~403 LOC
- `crates/rt/` — 21 files, ~7107 LOC
- `crates/syntax/` — 13 files, ~4574 LOC
- `crates/testdir/` — 6 files, ~1397 LOC
- `crates/tir/` — 5 files, ~1110 LOC
- `crates/types2/` — 55 files, ~15435 LOC
- `design/` — 11 files, ~1149 LOC
- `overlay/` — 1 files, ~14 LOC
- `overlay/cmd/` — 1 files, ~5 LOC
- `overlay/crypto/` — 1 files, ~7 LOC
- `overlay/golang.org/` — 4 files, ~62 LOC
- `overlay/hash/` — 1 files, ~42 LOC
- `overlay/internal/` — 8 files, ~147 LOC
- `overlay/math/` — 1 files, ~18 LOC
- `overlay/reflect/` — 1 files, ~281 LOC
- `overlay/runtime/` — 19 files, ~4538 LOC
- `overlay/syscall/` — 1 files, ~28 LOC
- `overlay/testing/` — 2 files, ~311 LOC
- `tests/` — 3 files, ~7807 LOC
- `tests/bench/` — 4 files, ~251 LOC
- `tests/diff/` — 68 files, ~4338 LOC
- `tests/gc/` — 3 files, ~745 LOC
- `tools/` — 4 files, ~198 LOC
- `tools/tpch/` — 5 files, ~106 LOC

## Top-level overview

- `(root)` — 9 files, ~808 LOC
- `.cargo` — 1 files, ~3 LOC
- `.github` — 1 files, ~29 LOC
- `crates` — 169 files, ~49230 LOC
- `design` — 11 files, ~1149 LOC
- `overlay` — 40 files, ~5453 LOC
- `tests` — 78 files, ~13141 LOC
- `tools` — 9 files, ~304 LOC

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
### `.github/`
- .github/workflows/ci.yml
### `crates/`
- crates/driver/Cargo.toml
- crates/driver/src/embed.rs
- crates/driver/src/main.rs
- crates/driver/src/pool.rs
- crates/driver/src/test.rs
- crates/driver/tests/diff.rs
- crates/driver/tests/tls.rs
- crates/emit/Cargo.toml
- crates/emit/src/barrier.rs
- crates/emit/src/calls.rs
- crates/emit/src/combine.rs
- crates/emit/src/data.rs
- crates/emit/src/expr.rs
- crates/emit/src/intrinsics.ll
- crates/emit/src/intrinsics_v3.ll
- crates/emit/src/lib.rs
- crates/emit/src/lifetime.rs
- crates/emit/src/liveness.rs
- crates/emit/src/rtype.rs
- crates/emit/src/runtime.rs
- crates/emit/src/stmt.rs
- crates/emit/src/units.rs
- crates/escape/Cargo.toml
- crates/escape/src/graph.rs
- crates/escape/src/lib.rs
- … (144 more)
### `design/`
- design/00-overview.md
- design/01-architecture.md
- design/02-frontend.md
- design/03-codegen.md
- design/04-runtime.md
- design/05-cgo-abi.md
- design/06-stdlib.md
- design/07-testing.md
- design/08-roadmap.md
- design/09-review.md
- design/README.md
### `overlay/`
- overlay/MANIFEST
- overlay/cmd/cgo/internal/test/issue9400_linux.go
- overlay/crypto/internal/boring/sig/sig_dyigo.go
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
- overlay/runtime/cgo_dyigo.go
- overlay/runtime/gc_dyigo.go
- overlay/runtime/heapdump_dyigo.go
- overlay/runtime/map_dyigo.go
- overlay/runtime/mfinal_dyigo.go
- overlay/runtime/misc.go
- … (15 more)
### `tests/`
- tests/bench/dispatch.go
- tests/bench/gc.go
- tests/bench/library.go
- tests/bench/mix.go
- tests/diff/arith.go
- tests/diff/arith.want
- tests/diff/basics.go
- tests/diff/basics.want
- tests/diff/bigresults.go
- tests/diff/bigresults.want
- tests/diff/cgo.want
- tests/diff/cgo/asm.S
- tests/diff/cgo/calls.c
- tests/diff/cgo/calls.go
- tests/diff/cgo/calls.h
- tests/diff/cgo/checks.go
- tests/diff/cgo/cxx.cc
- tests/diff/cgo/go.mod
- tests/diff/cgo/lib.c
- tests/diff/cgo/lib.h
- tests/diff/cgo/main.go
- tests/diff/cgo/sub/sub.go
- tests/diff/complex.go
- tests/diff/complex.want
- tests/diff/conc.go
- … (53 more)
### `tools/`
- tools/build-oracle.sh
- tools/check-barriers.py
- tools/compare-escape.py
- tools/record-diff.sh
- tools/tpch/README
- tools/tpch/counters.sh
- tools/tpch/env.sh
- tools/tpch/load.sh
- tools/tpch/paired.py

## Cargo.toml (first 30 lines)
```
[workspace]
resolver = "2"
members = ["crates/llvm", "crates/syntax", "crates/load", "crates/rt", "crates/driver", "crates/testdir", "crates/types2", "crates/tir", "crates/lower", "crates/inline", "crates/escape", "crates/emit", "crates/gccheck", "crates/regex", "crates/pgo"]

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

**Status: programs using the standard library work; the collector is still a
prototype.** The complete Go 1.27 language compiles, and the official standard
library is compiled from its sources: `fmt`, `os`, `reflect`, `encoding/json`, `net` and
others pass nearly all of their own tests. cgo works in both directions. Inlining and
escape analysis follow gc, so programs allocate as much as there. The scheduler is a port of
the official one. Still missing is the real collector: at present collections stop the world.
Numbers and plans are in [TODO.md](TODO.md), the
design is in [design/](design/README.md).

## Building

Requirements: Rust, a C compiler, `lld`, and the LLVM 18 *shared library* (package
`libllvm18`; no development files). Set `DYIGO_LLVM_LIB` if it is in an unusual place.

    git submodule update --init
    cargo build
    target/debug/dyigo run hello.go
    target/debug/dyigo run ./directory
    target/debug/dyigo build -o hello hello.go
    target/debug/dyigo emit-llvm hello.go

For use rather than development, `cargo build --release` gives a compiler in
`target/release` that is itself about a fifth faster.

Programs may contain `import "C"`. That needs the tool `cgo` of go1.27.4, which
`tools/build-oracle.sh` builds (with an installed Go), or which `DYIGO_CGO` names.

## Testing

    cargo build && cargo test --workspace
    target/debug/dyigo-testdir --ratchet tests/expected-pass.txt
    target/debug/dyigo-testdir --typesdata
    target/debug/dyigo test -short strings fmt encoding/json

The last three commands run the official tests in `reference/go/test`, the test data of
the official type checker, and the tests of library packages.
`tools/build-oracle.sh` builds the official toolchain for comparisons, and
`tools/record-diff.sh` uses it to record the expected results of `tests/diff`.

## Licence

BSD-style, as Go itself: see [LICENSE](LICENSE) and [NOTICE](NOTICE). This project
is not affiliated with or endorsed by Google or the Go project.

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
