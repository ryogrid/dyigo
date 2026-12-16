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

# Task: write wiki page 6.3 — "Type Representation and Predicates"

Repository: `/home/claude/dyigo/deepwiki2/.dwwm/worktree`
Write exactly this file: `/home/claude/dyigo/deepwiki2/6-Type-Checker-types2/6.3-Type-Representation-and-Predicates.md`

## What this page covers

Source files:

- `crates/types2/src/gcsizes.rs`
- `crates/types2/src/interface.rs`
- `crates/types2/src/named.rs`
- `crates/types2/src/predicates.rs`
- `crates/types2/src/struct_.rs`
- `crates/types2/src/termlist.rs`
- `crates/types2/src/types.rs`
- `crates/types2/src/typeset.rs`
- `crates/types2/src/typestring.rs`
- `crates/types2/src/typeterm.rs`
- `crates/types2/src/under.rs`
- `crates/types2/src/union.rs`

Child pages (link to them where relevant — paths are already relative to
this page's directory):

(none)

Sibling pages (same section — relative links):

- [6.1 Checker Core, Objects and Scopes](6.1-Checker-Core-Objects-and-Scopes.md)
- [6.2 Declarations, Resolution and Initialization Order](6.2-Declarations-Resolution-and-Initialization-Order.md)
- [6.4 Type Expressions, Signatures and Method Lookup](6.4-Type-Expressions-Signatures-and-Method-Lookup.md)
- [6.5 Expressions, Operands and Assignments](6.5-Expressions-Operands-and-Assignments.md)
- [6.6 Calls and Builtin Functions](6.6-Calls-and-Builtin-Functions.md)
- [6.7 Statements, Range and Returns](6.7-Statements-Range-and-Returns.md)
- [6.8 Generics: Instantiation, Inference and Unification](6.8-Generics-Instantiation-Inference-and-Unification.md)
- [6.9 Constant Values and Representation](6.9-Constant-Values-and-Representation.md)

Top-level sections (for context links — relative paths too; never replace
them with URLs):

- [1 Overview](../1-Overview.md)
- [2 Workspace and Build Configuration](../2-Workspace-and-Build-Configuration.md)
- [3 The dyigo Command (Driver)](../3-The-dyigo-Command-Driver.md)
- [4 Syntax: Scanner, AST and Parser](../4-Syntax-Scanner-AST-and-Parser.md)
- [5 Package Loading](../5-Package-Loading.md)
- [6 Type Checker (types2)](../6-Type-Checker-types2.md)
- [7 gc Compatibility Checks (gccheck)](../7-gc-Compatibility-Checks-gccheck.md)
- [8 Typed Intermediate Representation (TIR)](../8-Typed-Intermediate-Representation-TIR.md)
- [9 Lowering to TIR](../9-Lowering-to-TIR.md)
- [10 TIR Optimizations](../10-TIR-Optimizations.md)
- [11 Code Generation (emit)](../11-Code-Generation-emit.md)
- [12 LLVM Backend](../12-LLVM-Backend.md)
- [13 Runtime (crates/rt)](../13-Runtime-crates-rt.md)
- [14 Standard Library Overlay](../14-Standard-Library-Overlay.md)
- [15 Official Test Runner (dyigo-testdir)](../15-Official-Test-Runner-dyigo-testdir.md)
- [16 Glossary](../16-Glossary.md)

## Page structure

1. `# Type Representation and Predicates` first line, then the `<details>` source block (see
   conventions).
2. One-paragraph purpose — what this part of the system concretely does.
3. `## Responsibilities` — bullet list of real duties.
4. `## Processing flow` — **a Mermaid `sequenceDiagram` or `flowchart`**
   tracing the actual execution path through the named functions/files.
   This is the most important section: a reader must be able to see *how the
   code runs*, not just what exists.
5. `## Key files` — table `file | role` citing `path:Symbol`.
6. `## Public API / entry points` — signatures other code calls (omit if none).
7. `## Key data structures` — the central structs/classes/records this
   component is built around. For EACH one: quote the definition verbatim
   in a fenced code block, cite `path:Symbol`, and explain every important
   field plus the invariants connecting them. Mandatory whenever such
   types exist in the page's sources — if none do, omit the section.
8. `## Internal structure` — state, notable patterns and gotchas (a second
   diagram here is welcome when it clarifies flow).
9. `## Edge cases and invariants` — concurrency rules, error/failure paths,
   limits, important constants and why they are what they are (omit only if
   genuinely nothing exists).
10. `Sources:` — repo-relative list at the end.

Keep it dense and specific: name real functions, structs, constants, config
knobs. Cover the mechanics a reader cannot guess — how the code behaves
under contention, on malformed input, at boundaries. 120–400 lines is a
good target; use more when the component is genuinely complex.
