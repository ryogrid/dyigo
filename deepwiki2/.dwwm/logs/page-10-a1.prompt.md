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

   - [`internal/parser/parser.go`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/internal/parser/parser.go)

   </details>
   ````

   Link targets use the blob base `https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08` when it is a URL; when it is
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
   documents, are not wiki pages: they follow rule 2's `https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08` rule.)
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

# Task: patch wiki page 10 — "TIR Optimizations"

Repository: `/home/claude/dyigo/deepwiki2/.dwwm/worktree`
Edit this file in place: `/home/claude/dyigo/deepwiki2/10-TIR-Optimizations.md`
This task edits the existing file in place instead of writing it out. The
conventions' instruction to "write exactly the file path you are given" is
replaced by this instruction: do not re-create the file, edit it.

This page is related to a change in the repository. The "Why this page is
being refreshed" section appended at the end of this prompt gives the reason,
and "Files changed" names the changed files that concern it (it may be empty
when the reason alone explains the refresh).

## How to see what changed

Run this to see only what changed since the page was generated (if it fails, read the changed files instead):

```sh
git diff 1bcf467c9 6b7e8bccae56 -- crates/driver/src/main.rs crates/emit/src/lib.rs crates/inline/src/bounds.rs crates/inline/src/devirt.rs crates/inline/src/lib.rs crates/tir/src/lib.rs
```

## How to work

1. Read the page first. Then check the change (above). Read further sources
   only when the diff alone is not enough to update the page correctly.
2. Use targeted edits only, changing just the outdated spots in place.
   Never re-create or write out the whole file.
3. Leave every paragraph, table, diagram and code quote the change does not
   affect byte-for-byte unchanged. No stylistic rewording, no reformatting.
4. If the change does not affect what the page says, make NO edits.

## Must check (edit only if affected)

- The `<details>` source list and the `Sources:` list: KEEP existing entries,
  remove only deleted files, add newly relevant sources. The conventions rule
  "list only files you really read" does not apply to this task.
- Source links: re-point to the current blob base `https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08` only in the
  spots you edit and for changed files. Leave all other links as they are.
- `## Key data structures`: if a quoted definition changed, re-quote it
  verbatim from the current code — never keep a stale definition.
- Mermaid diagrams: only if the flow changed; if so, replace the whole
  diagram block.
- Drop references to deleted files and any citation of test files
  (`*_test.go`).
- Address the stated refresh reason (e.g. link a new child page, drop links
  to removed pages). Links between wiki pages stay relative paths from this
  page's directory, never URLs.

## Forbidden

- Changing the H1 title.
- Adding the footer line `<sub>Generated by deepwiki-with-muse ...` (the tool
  adds it).
- Editing any file other than `/home/claude/dyigo/deepwiki2/10-TIR-Optimizations.md`.

## Large changes

Only when most of the page (about half or more) is outdated may you replace
whole sections. Even then, keep the sections the change does not affect.

All source files for this page (full coverage list, not just the changed
ones):

- `crates/driver/src/main.rs`
- `crates/emit/src/lib.rs`
- `crates/escape/Cargo.toml`
- `crates/escape/src/graph.rs`
- `crates/escape/src/lib.rs`
- `crates/escape/src/variant.rs`
- `crates/inline/Cargo.toml`
- `crates/inline/src/bounds.rs`
- `crates/inline/src/devirt.rs`
- `crates/inline/src/lib.rs`
- `crates/pgo/Cargo.toml`
- `crates/pgo/src/lib.rs`
- `crates/tir/src/lib.rs`
- `crates/tir/src/scc.rs`

Child pages (relative links):

- [10.1 Inlining](10-TIR-Optimizations/10.1-Inlining.md)
- [10.2 Devirtualization](10-TIR-Optimizations/10.2-Devirtualization.md)
- [10.3 Bounds-Check-Free Loop Splitting](10-TIR-Optimizations/10.3-Bounds-Check-Free-Loop-Splitting.md)
- [10.4 Escape Analysis](10-TIR-Optimizations/10.4-Escape-Analysis.md)
- [10.5 Caller-Allocated Result Variants](10-TIR-Optimizations/10.5-Caller-Allocated-Result-Variants.md)
- [10.6 Profile-Guided Optimization](10-TIR-Optimizations/10.6-Profile-Guided-Optimization.md)
- [10.7 Hoisting Fields and Globals out of Loops](10-TIR-Optimizations/10.7-Hoisting-Fields-And-Globals-Out-Of-Loops.md)

## Your result

Report exactly ONE line as your result for this task — never echo the
page:

- `EDITED: <short summary of what you changed>`
- `NO_CHANGE: <why the page is still accurate>`


## Why this page is being refreshed

its recorded source files changed; new child page 10.7 "Hoisting Fields and Globals out of Loops" was added — link it from this page

## Files changed since the page was generated

- `crates/driver/src/main.rs`
- `crates/emit/src/lib.rs`
- `crates/inline/src/bounds.rs`
- `crates/inline/src/devirt.rs`
- `crates/inline/src/lib.rs`
- `crates/tir/src/lib.rs`


Reminder: report exactly ONE line as your result — `EDITED: …` or `NO_CHANGE: …` — and nothing else.
