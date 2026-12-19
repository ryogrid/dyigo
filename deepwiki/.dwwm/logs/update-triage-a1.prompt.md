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

# Task: triage an incremental wiki update for `/home/claude/dyigo/deepwiki2/.dwwm/worktree`

The repository at `/home/claude/dyigo/deepwiki2/.dwwm/worktree` (a pinned snapshot at the target commit) has
an existing generated wiki under `/home/claude/dyigo/deepwiki2`. Files changed since the wiki was
last generated. Decide which wiki pages must be refreshed or created — and
nothing more: every page you name costs a full regeneration.

You may inspect the repository (diff-relevant code, callers) and read the
existing wiki pages under `/home/claude/dyigo/deepwiki2` to judge relevance. Do NOT edit any
file.

## Changed files

- `README.md`
- `TODO.md`
- `crates/driver/src/goasm.rs`
- `crates/driver/src/main.rs`
- `crates/emit/src/barrier.rs`
- `crates/emit/src/defers.rs`
- `crates/emit/src/expr.rs`
- `crates/emit/src/lib.rs`
- `crates/emit/src/runtime.rs`
- `crates/emit/src/stmt.rs`
- `crates/inline/src/bounds.rs`
- `crates/inline/src/devirt.rs`
- `crates/inline/src/lib.rs`
- `crates/llvm/examples/compile.rs`
- `crates/llvm/src/lib.rs`
- `crates/load/src/lib.rs`
- `crates/load/src/overlay.rs`
- `crates/load/src/test.rs`
- `crates/lower/src/call.rs`
- `crates/lower/src/link.rs`
- `crates/lower/src/types.rs`
- `crates/rt/src/asm.rs`
- `crates/rt/src/cgo.rs`
- `crates/rt/src/goasm.rs`
- `crates/rt/src/lib.rs`
- `crates/rt/src/lock.rs`
- `crates/rt/src/os.rs`
- `crates/rt/src/panic.rs`
- `crates/rt/src/print.rs`
- `crates/rt/src/proc.rs`
- `crates/rt/src/runtime2.rs`
- `crates/rt/src/signal.rs`
- `crates/rt/src/stack.rs`
- `crates/rt/src/symtab.rs`
- `crates/tir/src/lib.rs`
- `crates/tir/src/visit.rs`
- `overlay/MANIFEST`
- `overlay/runtime/gc_dyigo.go`
- `overlay/runtime/mprof_dyigo.go`
- `overlay/runtime/symtab.go`

## Added files

- `bench/fft/README.md`
- `bench/fft/c/fft.c`
- `bench/fft/go.mod`
- `bench/fft/main.go`
- `bench/fft/run.sh`
- `crates/emit/src/nonnil.rs`
- `crates/inline/src/hoist.rs`
- `crates/rt/src/cpuprof.rs`
- `crates/tir/src/callers.rs`
- `deepwiki2/1-Overview.md`
- `deepwiki2/10-TIR-Optimizations.md`
- `deepwiki2/10-TIR-Optimizations/10.1-Inlining.md`
- `deepwiki2/10-TIR-Optimizations/10.2-Devirtualization.md`
- `deepwiki2/10-TIR-Optimizations/10.3-Bounds-Check-Free-Loop-Splitting.md`
- `deepwiki2/10-TIR-Optimizations/10.4-Escape-Analysis.md`
- `deepwiki2/10-TIR-Optimizations/10.5-Caller-Allocated-Result-Variants.md`
- `deepwiki2/10-TIR-Optimizations/10.6-Profile-Guided-Optimization.md`
- `deepwiki2/11-Code-Generation-emit.md`
- `deepwiki2/11-Code-Generation-emit/11.1-Emitter-Core-and-Function-State.md`
- `deepwiki2/11-Code-Generation-emit/11.2-Modules-Static-Data-and-Read-Only-Globals.md`
- `deepwiki2/11-Code-Generation-emit/11.3-Expression-Emission.md`
- `deepwiki2/11-Code-Generation-emit/11.4-Statement-and-Control-Flow-Emission.md`
- `deepwiki2/11-Code-Generation-emit/11.5-Runtime-Calls-Allocation-and-Write-Barriers.md`
- `deepwiki2/11-Code-Generation-emit/11.6-Defers-Variable-Lifetimes-and-Liveness.md`
- `deepwiki2/11-Code-Generation-emit/11.7-Type-Descriptors-and-Itabs.md`
- `deepwiki2/11-Code-Generation-emit/11.8-Dynamic-Calls-for-reflect.md`
- `deepwiki2/12-LLVM-Backend.md`
- `deepwiki2/12-LLVM-Backend/12.1-LLVM-Interface-and-Target-Levels.md`
- `deepwiki2/12-LLVM-Backend/12.2-Post-Optimization-Passes-Late-Changes-and-Keep-Alive.md`
- `deepwiki2/13-Runtime-crates-rt.md`
- `deepwiki2/13-Runtime-crates-rt/13.1-Runtime-Entry-OS-Services-and-Printing.md`
- `deepwiki2/13-Runtime-crates-rt/13.10-cgo-Calls-Between-Go-and-C.md`
- `deepwiki2/13-Runtime-crates-rt/13.11-Runtime-Types-Interfaces-Maps-and-Strings.md`
- `deepwiki2/13-Runtime-crates-rt/13.12-Accelerated-Primitives-Crypto-CRC-Memory-and-Randomness.md`
- `deepwiki2/13-Runtime-crates-rt/13.2-Scheduler-Data-Structures.md`
- `deepwiki2/13-Runtime-crates-rt/13.3-Goroutine-Scheduler.md`
- `deepwiki2/13-Runtime-crates-rt/13.4-Goroutine-Stacks-and-Context-Switches.md`
- `deepwiki2/13-Runtime-crates-rt/13.5-Defer-Panic-and-Recover.md`
- `deepwiki2/13-Runtime-crates-rt/13.6-Garbage-Collector-Integration.md`
- `deepwiki2/13-Runtime-crates-rt/13.7-Symbol-Tables-and-Tracebacks.md`
- `deepwiki2/13-Runtime-crates-rt/13.8-Signal-Handling.md`
- `deepwiki2/13-Runtime-crates-rt/13.9-Network-Poller-Timers-and-Tracing-Stubs.md`
- `deepwiki2/14-Standard-Library-Overlay.md`
- `deepwiki2/14-Standard-Library-Overlay/14.1-Overlay-Mechanism-and-MANIFEST.md`
- `deepwiki2/14-Standard-Library-Overlay/14.2-Assembly-Replacements-in-Crypto-and-Hashing.md`
- `deepwiki2/14-Standard-Library-Overlay/14.3-CPU-Detection-ABI-and-System-Call-Shims.md`
- `deepwiki2/14-Standard-Library-Overlay/14.4-Testing-Package-Support.md`
- `deepwiki2/15-Official-Test-Runner-dyigo-testdir.md`
- `deepwiki2/15-Official-Test-Runner-dyigo-testdir/15.1-Test-Selection-and-Recipes.md`
- `deepwiki2/15-Official-Test-Runner-dyigo-testdir/15.2-Running-Tests-and-errorcheck-Verification.md`
- `deepwiki2/15-Official-Test-Runner-dyigo-testdir/15.3-Type-Checker-Test-Suites.md`
- `deepwiki2/15-Official-Test-Runner-dyigo-testdir/15.4-Regular-Expression-Matcher.md`
- `deepwiki2/16-Glossary.md`
- `deepwiki2/2-Workspace-and-Build-Configuration.md`
- `deepwiki2/3-The-dyigo-Command-Driver.md`
- `deepwiki2/3-The-dyigo-Command-Driver/3.1-Command-Line-Interface-and-Options.md`
- `deepwiki2/3-The-dyigo-Command-Driver/3.2-Front-End-Pipeline-Load-Check-Lower.md`
- `deepwiki2/3-The-dyigo-Command-Driver/3.3-Object-Generation-Caching-and-Parallelism.md`
- `deepwiki2/3-The-dyigo-Command-Driver/3.4-Linking-the-Executable.md`
- `deepwiki2/3-The-dyigo-Command-Driver/3.5-The-dyigo-test-Subcommand.md`
- `deepwiki2/3-The-dyigo-Command-Driver/3.6-go-embed-Resolution.md`
- `deepwiki2/3-The-dyigo-Command-Driver/3.7-Go-Assembly-Integration.md`
- `deepwiki2/3-The-dyigo-Command-Driver/3.8-Compiler-Memory-Allocator.md`
- `deepwiki2/4-Syntax-Scanner-AST-and-Parser.md`
- `deepwiki2/4-Syntax-Scanner-AST-and-Parser/4.1-Scanner-and-Source-Positions.md`
- `deepwiki2/4-Syntax-Scanner-AST-and-Parser/4.2-Syntax-Tree-and-Printer.md`
- `deepwiki2/4-Syntax-Scanner-AST-and-Parser/4.3-Parser-and-Branch-Checks.md`
- `deepwiki2/5-Package-Loading.md`
- `deepwiki2/5-Package-Loading/5.1-Loader-and-Package-Discovery.md`
- `deepwiki2/5-Package-Loading/5.2-Modules-Vendoring-and-the-Module-Cache.md`
- `deepwiki2/5-Package-Loading/5.3-Build-Tags-and-File-Selection.md`
- `deepwiki2/5-Package-Loading/5.4-cgo-Package-Processing.md`
- `deepwiki2/6-Type-Checker-types2.md`
- `deepwiki2/6-Type-Checker-types2/6.1-Checker-Core-Objects-and-Scopes.md`
- `deepwiki2/6-Type-Checker-types2/6.2-Declarations-Resolution-and-Initialization-Order.md`
- `deepwiki2/6-Type-Checker-types2/6.3-Type-Representation-and-Predicates.md`
- `deepwiki2/6-Type-Checker-types2/6.4-Type-Expressions-Signatures-and-Method-Lookup.md`
- `deepwiki2/6-Type-Checker-types2/6.5-Expressions-Operands-and-Assignments.md`
- `deepwiki2/6-Type-Checker-types2/6.6-Calls-and-Builtin-Functions.md`
- `deepwiki2/6-Type-Checker-types2/6.7-Statements-Range-and-Returns.md`
- `deepwiki2/6-Type-Checker-types2/6.8-Generics-Instantiation-Inference-and-Unification.md`
- `deepwiki2/6-Type-Checker-types2/6.9-Constant-Values-and-Representation.md`
- `deepwiki2/7-gc-Compatibility-Checks-gccheck.md`
- `deepwiki2/7-gc-Compatibility-Checks-gccheck/7.1-Directives-Linknames-and-Embed-Patterns.md`
- `deepwiki2/7-gc-Compatibility-Checks-gccheck/7.2-Type-Size-and-Frame-Limits.md`
- `deepwiki2/8-Typed-Intermediate-Representation-TIR.md`
- `deepwiki2/8-Typed-Intermediate-Representation-TIR/8.1-Program-Functions-and-Statements.md`
- `deepwiki2/8-Typed-Intermediate-Representation-TIR/8.2-Interned-Concrete-Types.md`
- `deepwiki2/8-Typed-Intermediate-Representation-TIR/8.3-Traversal-and-Call-Graph-Components.md`
- `deepwiki2/9-Lowering-to-TIR.md`
- `deepwiki2/9-Lowering-to-TIR/9.1-Lowering-Driver-and-Package-Functions.md`
- `deepwiki2/9-Lowering-to-TIR/9.2-Type-Translation-and-Method-Sets.md`
- `deepwiki2/9-Lowering-to-TIR/9.3-Expressions-and-Builtins.md`
- `deepwiki2/9-Lowering-to-TIR/9.4-Calls-Closures-go-and-defer.md`
- `deepwiki2/9-Lowering-to-TIR/9.5-Statements-and-Range-over-Func.md`
- `deepwiki2/9-Lowering-to-TIR/9.6-Static-Initialization-and-Linknames.md`
- `deepwiki2/README.md`
- `overlay/runtime/cpuprof_dyigo.go`

## Deleted files

(none)

## Pages already selected (their recorded sources include a changed file)

These will be refreshed anyway — do not repeat them in `related`.

- 1 "Overview" — `README.md`, `TODO.md`, `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/llvm/src/lib.rs`, `crates/load/src/lib.rs`, `crates/rt/src/lib.rs`, `crates/tir/src/lib.rs` …
- 2 "Workspace and Build Configuration" — `README.md`, `crates/driver/src/main.rs`, `crates/emit/src/runtime.rs`, `crates/llvm/src/lib.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/symtab.rs`
- 3 "The dyigo Command (Driver)" — `crates/driver/src/goasm.rs`, `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`
- 3.1 "Command-Line Interface and Options" — `crates/driver/src/main.rs`, `crates/llvm/src/lib.rs`
- 3.2 "Front-End Pipeline: Load, Check, Lower" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/inline/src/lib.rs`, `crates/load/src/lib.rs`
- 3.3 "Object Generation, Caching and Parallelism" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/llvm/src/lib.rs`
- 3.4 "Linking the Executable" — `crates/driver/src/goasm.rs`, `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/load/src/lib.rs`, `crates/rt/src/lib.rs`
- 3.5 "The dyigo test Subcommand" — `crates/driver/src/main.rs`, `crates/load/src/test.rs`
- 3.6 "go:embed Resolution" — `crates/driver/src/main.rs`
- 3.7 "Go Assembly Integration" — `crates/driver/src/goasm.rs`, `crates/driver/src/main.rs`, `crates/load/src/lib.rs`, `crates/load/src/overlay.rs`, `crates/rt/src/goasm.rs`, `crates/tir/src/lib.rs`
- 3.8 "Compiler Memory Allocator" — `crates/driver/src/main.rs`
- 4 "Syntax: Scanner, AST and Parser" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`
- 4.1 "Scanner and Source Positions" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`
- 4.2 "Syntax Tree and Printer" — `crates/load/src/lib.rs`
- 4.3 "Parser and Branch Checks" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`
- 5 "Package Loading" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`, `crates/load/src/overlay.rs`, `crates/load/src/test.rs`
- 5.1 "Loader and Package Discovery" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`, `crates/load/src/overlay.rs`, `crates/load/src/test.rs`
- 5.2 "Modules, Vendoring and the Module Cache" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`
- 5.3 "Build Tags and File Selection" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`, `crates/load/src/overlay.rs`
- 5.4 "cgo Package Processing" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`
- 6 "Type Checker (types2)" — `crates/driver/src/main.rs`
- 6.1 "Checker Core, Objects and Scopes" — `crates/driver/src/main.rs`
- 7 "gc Compatibility Checks (gccheck)" — `crates/driver/src/main.rs`
- 7.1 "Directives, Linknames and Embed Patterns" — `crates/driver/src/main.rs`
- 7.2 "Type, Size and Frame Limits" — `crates/driver/src/main.rs`
- 8 "Typed Intermediate Representation (TIR)" — `crates/driver/src/main.rs`, `crates/tir/src/lib.rs`, `crates/tir/src/visit.rs`
- 8.1 "Program, Functions and Statements" — `crates/driver/src/main.rs`, `crates/emit/src/expr.rs`, `crates/emit/src/stmt.rs`, `crates/inline/src/devirt.rs`, `crates/inline/src/lib.rs`, `crates/lower/src/call.rs`, `crates/tir/src/lib.rs`
- 8.2 "Interned Concrete Types" — `crates/lower/src/types.rs`, `crates/tir/src/lib.rs`
- 8.3 "Traversal and Call-Graph Components" — `crates/inline/src/devirt.rs`, `crates/inline/src/lib.rs`, `crates/tir/src/lib.rs`, `crates/tir/src/visit.rs`
- 9 "Lowering to TIR" — `crates/driver/src/goasm.rs`, `crates/driver/src/main.rs`, `crates/lower/src/link.rs`, `crates/lower/src/types.rs`
- 9.1 "Lowering Driver and Package Functions" — `crates/driver/src/main.rs`, `crates/lower/src/link.rs`, `crates/lower/src/types.rs`
- 9.2 "Type Translation and Method Sets" — `crates/lower/src/types.rs`, `crates/tir/src/lib.rs`
- 9.3 "Expressions and Builtins" — `crates/lower/src/call.rs`, `crates/tir/src/lib.rs`
- 9.4 "Calls, Closures, go and defer" — `crates/lower/src/call.rs`, `crates/lower/src/link.rs`, `crates/lower/src/types.rs`, `crates/tir/src/lib.rs`
- 9.5 "Statements and Range-over-Func" — `crates/emit/src/stmt.rs`, `crates/lower/src/call.rs`, `crates/tir/src/lib.rs`
- 9.6 "Static Initialization and Linknames" — `crates/emit/src/lib.rs`, `crates/lower/src/call.rs`, `crates/lower/src/link.rs`, `crates/rt/src/lib.rs`, `crates/tir/src/lib.rs`
- 10 "TIR Optimizations" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/inline/src/bounds.rs`, `crates/inline/src/devirt.rs`, `crates/inline/src/lib.rs`, `crates/tir/src/lib.rs`
- 10.1 "Inlining" — `crates/driver/src/main.rs`, `crates/emit/src/stmt.rs`, `crates/inline/src/devirt.rs`, `crates/inline/src/lib.rs`, `crates/tir/src/lib.rs`
- 10.2 "Devirtualization" — `crates/driver/src/main.rs`, `crates/emit/src/defers.rs`, `crates/inline/src/devirt.rs`, `crates/inline/src/lib.rs`, `crates/tir/src/lib.rs`
- 10.3 "Bounds-Check-Free Loop Splitting" — `crates/driver/src/main.rs`, `crates/emit/src/expr.rs`, `crates/inline/src/bounds.rs`, `crates/inline/src/lib.rs`, `crates/tir/src/lib.rs`, `crates/tir/src/visit.rs`
- 10.4 "Escape Analysis" — `crates/driver/src/main.rs`, `crates/tir/src/lib.rs`
- 10.5 "Caller-Allocated Result Variants" — `crates/emit/src/expr.rs`, `crates/emit/src/lib.rs`, `crates/tir/src/lib.rs`
- 10.6 "Profile-Guided Optimization" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/stmt.rs`, `crates/inline/src/devirt.rs`, `crates/inline/src/lib.rs`
- 11 "Code Generation (emit)" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/runtime.rs`
- 11.1 "Emitter Core and Function State" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/runtime.rs`
- 11.2 "Modules, Static Data and Read-Only Globals" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/runtime.rs`, `crates/tir/src/lib.rs`
- 11.3 "Expression Emission" — `crates/emit/src/expr.rs`, `crates/tir/src/lib.rs`
- 11.4 "Statement and Control-Flow Emission" — `crates/emit/src/lib.rs`, `crates/emit/src/stmt.rs`, `crates/tir/src/lib.rs`
- 11.5 "Runtime Calls, Allocation and Write Barriers" — `crates/emit/src/barrier.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/runtime.rs`
- 11.6 "Defers, Variable Lifetimes and Liveness" — `crates/emit/src/defers.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/stmt.rs`, `crates/tir/src/lib.rs`
- 11.7 "Type Descriptors and Itabs" — `crates/emit/src/expr.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/stmt.rs`, `crates/lower/src/link.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/os.rs`, `crates/tir/src/lib.rs`
- 11.8 "Dynamic Calls for reflect" — `crates/emit/src/lib.rs`, `crates/load/src/overlay.rs`, `crates/rt/src/panic.rs`
- 12 "LLVM Backend" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/llvm/examples/compile.rs`, `crates/llvm/src/lib.rs`
- 12.1 "LLVM Interface and Target Levels" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/llvm/examples/compile.rs`, `crates/llvm/src/lib.rs`, `crates/rt/src/lib.rs`
- 12.2 "Post-Optimization Passes: Late Changes and Keep-Alive" — `crates/emit/src/barrier.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/runtime.rs`, `crates/llvm/src/lib.rs`
- 13 "Runtime (crates/rt)" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/lower/src/link.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/proc.rs`, `crates/rt/src/runtime2.rs`
- 13.1 "Runtime Entry, OS Services and Printing" — `crates/emit/src/lib.rs`, `crates/emit/src/stmt.rs`, `crates/lower/src/link.rs`, `crates/rt/src/asm.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/lock.rs`, `crates/rt/src/os.rs`, `crates/rt/src/print.rs` …
- 13.2 "Scheduler Data Structures" — `crates/emit/src/runtime.rs`, `crates/rt/src/proc.rs`, `crates/rt/src/runtime2.rs`, `crates/rt/src/stack.rs`
- 13.3 "Goroutine Scheduler" — `crates/rt/src/asm.rs`, `crates/rt/src/lock.rs`, `crates/rt/src/proc.rs`, `crates/rt/src/runtime2.rs`, `crates/rt/src/stack.rs`
- 13.4 "Goroutine Stacks and Context Switches" — `crates/emit/src/runtime.rs`, `crates/rt/src/asm.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/lock.rs`, `crates/rt/src/proc.rs`, `crates/rt/src/runtime2.rs`, `crates/rt/src/stack.rs`, `crates/rt/src/symtab.rs`
- 13.5 "Defer, Panic and Recover" — `crates/emit/src/lib.rs`, `crates/emit/src/runtime.rs`, `crates/emit/src/stmt.rs`, `crates/lower/src/link.rs`, `crates/rt/src/cgo.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/panic.rs`, `crates/rt/src/runtime2.rs` …
- 13.6 "Garbage Collector Integration" — `crates/emit/src/barrier.rs`, `crates/emit/src/lib.rs`, `crates/emit/src/runtime.rs`, `crates/load/src/overlay.rs`, `crates/lower/src/link.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/proc.rs`, `overlay/runtime/gc_dyigo.go` …
- 13.7 "Symbol Tables and Tracebacks" — `crates/rt/src/symtab.rs`, `overlay/runtime/symtab.go`
- 13.8 "Signal Handling" — `crates/driver/src/main.rs`, `crates/emit/src/lib.rs`, `crates/lower/src/link.rs`, `crates/rt/src/cgo.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/panic.rs`, `crates/rt/src/proc.rs`, `crates/rt/src/runtime2.rs` …
- 13.9 "Network Poller, Timers and Tracing Stubs" — `crates/load/src/overlay.rs`, `crates/rt/src/os.rs`, `crates/rt/src/proc.rs`, `crates/rt/src/runtime2.rs`, `overlay/MANIFEST`
- 13.10 "cgo Calls Between Go and C" — `crates/lower/src/link.rs`, `crates/rt/src/asm.rs`, `crates/rt/src/cgo.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/panic.rs`, `crates/rt/src/proc.rs`, `crates/rt/src/runtime2.rs`, `crates/rt/src/signal.rs`
- 13.11 "Runtime Types, Interfaces, Maps and Strings" — `crates/emit/src/expr.rs`, `crates/emit/src/runtime.rs`, `crates/emit/src/stmt.rs`, `crates/lower/src/link.rs`, `crates/rt/src/lib.rs`, `crates/rt/src/os.rs`
- 13.12 "Accelerated Primitives: Crypto, CRC, Memory and Randomness" — `crates/emit/src/runtime.rs`, `crates/rt/src/lib.rs`
- 14 "Standard Library Overlay" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`, `crates/load/src/overlay.rs`, `overlay/MANIFEST`
- 14.1 "Overlay Mechanism and MANIFEST" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`, `crates/load/src/overlay.rs`, `crates/load/src/test.rs`, `overlay/MANIFEST`, `overlay/runtime/gc_dyigo.go`
- 14.2 "Assembly Replacements in Crypto and Hashing" — `crates/load/src/lib.rs`, `crates/load/src/overlay.rs`, `overlay/MANIFEST`
- 14.3 "CPU Detection, ABI and System Call Shims" — `crates/driver/src/main.rs`, `crates/inline/src/lib.rs`, `crates/load/src/overlay.rs`, `crates/lower/src/call.rs`, `crates/lower/src/link.rs`, `crates/rt/src/os.rs`, `crates/tir/src/lib.rs`, `overlay/MANIFEST`
- 14.4 "Testing Package Support" — `crates/driver/src/main.rs`, `crates/load/src/lib.rs`, `crates/load/src/overlay.rs`, `crates/load/src/test.rs`, `overlay/MANIFEST`
- 16 "Glossary" — `README.md`, `crates/emit/src/lib.rs`, `crates/rt/src/lib.rs`, `crates/tir/src/lib.rs`

## Candidate pages (they import changed code — reverse dependencies)

Include one in `related` only if the change actually alters what that page
describes (e.g. a signature, behaviour or data structure it documents).

(none)

## New code not covered by any page

- `bench/fft/c/fft.c`
- `bench/fft/main.go`
- `bench/fft/run.sh`
- `crates/emit/src/nonnil.rs`
- `crates/inline/src/hoist.rs`
- `crates/rt/src/cpuprof.rs`
- `crates/tir/src/callers.rs`
- `overlay/runtime/cpuprof_dyigo.go`

## Existing page catalog

`id | title | file | kind | parent | sources`

- 1 | Overview | 1-Overview.md | index | parent=- | .cargo/config.toml, Cargo.toml, README.md, TODO.md, crates/driver/Cargo.toml, crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/emit/src/units.rs, … (+11)
- 2 | Workspace and Build Configuration | 2-Workspace-and-Build-Configuration.md | leaf | parent=- | .cargo/config.toml, .gitmodules, Cargo.lock, Cargo.toml, README.md, crates/driver/Cargo.toml, crates/driver/src/main.rs, crates/emit/Cargo.toml, … (+20)
- 3 | The dyigo Command (Driver) | 3-The-dyigo-Command-Driver.md | section | parent=- | Cargo.toml, crates/driver/Cargo.toml, crates/driver/src/embed.rs, crates/driver/src/goasm.rs, crates/driver/src/main.rs, crates/driver/src/pool.rs, crates/driver/src/test.rs, crates/emit/src/lib.rs, … (+2)
- 3.1 | Command-Line Interface and Options | 3-The-dyigo-Command-Driver/3.1-Command-Line-Interface-and-Options.md | leaf | parent=3 | crates/driver/Cargo.toml, crates/driver/src/main.rs, crates/driver/src/test.rs, crates/llvm/src/lib.rs, crates/rt/src/level.rs
- 3.2 | Front-End Pipeline: Load, Check, Lower | 3-The-dyigo-Command-Driver/3.2-Front-End-Pipeline-Load-Check-Lower.md | leaf | parent=3 | crates/driver/src/main.rs, crates/driver/src/test.rs, crates/emit/src/lib.rs, crates/emit/src/units.rs, crates/escape/src/lib.rs, crates/gccheck/src/lib.rs, crates/inline/src/lib.rs, crates/load/src/lib.rs, … (+3)
- 3.3 | Object Generation, Caching and Parallelism | 3-The-dyigo-Command-Driver/3.3-Object-Generation-Caching-and-Parallelism.md | leaf | parent=3 | crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/emit/src/units.rs, crates/llvm/src/lib.rs
- 3.4 | Linking the Executable | 3-The-dyigo-Command-Driver/3.4-Linking-the-Executable.md | leaf | parent=3 | .cargo/config.toml, Cargo.toml, crates/driver/src/goasm.rs, crates/driver/src/main.rs, crates/driver/src/test.rs, crates/emit/src/lib.rs, crates/emit/src/units.rs, crates/load/src/cgo.rs, … (+3)
- 3.5 | The dyigo test Subcommand | 3-The-dyigo-Command-Driver/3.5-The-dyigo-test-Subcommand.md | leaf | parent=3 | crates/driver/src/main.rs, crates/driver/src/test.rs, crates/load/src/test.rs, overlay/testing/internal/testdeps/deps.go
- 3.6 | go:embed Resolution | 3-The-dyigo-Command-Driver/3.6-go-embed-Resolution.md | leaf | parent=3 | crates/driver/src/embed.rs, crates/driver/src/main.rs, crates/gccheck/src/decls.rs, crates/gccheck/src/directives.rs, crates/lower/src/lib.rs, crates/lower/src/stat.rs, crates/syntax/src/ast.rs
- 3.7 | Go Assembly Integration | 3-The-dyigo-Command-Driver/3.7-Go-Assembly-Integration.md | leaf | parent=3 | crates/driver/src/goasm.rs, crates/driver/src/main.rs, crates/goobj/Cargo.toml, crates/goobj/src/elf.rs, crates/goobj/src/lib.rs, crates/load/src/lib.rs, crates/load/src/overlay.rs, crates/lower/src/lib.rs, … (+2)
- 3.8 | Compiler Memory Allocator | 3-The-dyigo-Command-Driver/3.8-Compiler-Memory-Allocator.md | leaf | parent=3 | Cargo.toml, crates/driver/src/main.rs, crates/driver/src/pool.rs, crates/emit/src/units.rs
- 4 | Syntax: Scanner, AST and Parser | 4-Syntax-Scanner-AST-and-Parser.md | section | parent=- | crates/driver/src/main.rs, crates/load/src/cgo.rs, crates/load/src/lib.rs, crates/load/src/tags.rs, crates/syntax/Cargo.toml, crates/syntax/src/ast.rs, crates/syntax/src/branches.rs, crates/syntax/src/constraint.rs, … (+3)
- 4.1 | Scanner and Source Positions | 4-Syntax-Scanner-AST-and-Parser/4.1-Scanner-and-Source-Positions.md | leaf | parent=4 | crates/driver/src/main.rs, crates/load/src/lib.rs, crates/syntax/src/hash.rs, crates/syntax/src/lib.rs, crates/syntax/src/line.rs, crates/syntax/src/parser.rs, crates/syntax/src/scanner.rs, crates/syntax/src/unicode.rs
- 4.2 | Syntax Tree and Printer | 4-Syntax-Scanner-AST-and-Parser/4.2-Syntax-Tree-and-Printer.md | leaf | parent=4 | crates/gccheck/src/frames.rs, crates/load/src/lib.rs, crates/syntax/src/ast.rs, crates/syntax/src/branches.rs, crates/syntax/src/lib.rs, crates/syntax/src/parser.rs, crates/syntax/src/printer.rs, crates/syntax/src/scanner.rs, … (+2)
- 4.3 | Parser and Branch Checks | 4-Syntax-Scanner-AST-and-Parser/4.3-Parser-and-Branch-Checks.md | leaf | parent=4 | crates/driver/src/main.rs, crates/load/src/lib.rs, crates/syntax/src/ast.rs, crates/syntax/src/branches.rs, crates/syntax/src/hash.rs, crates/syntax/src/lib.rs, crates/syntax/src/parser.rs, crates/syntax/src/scanner.rs
- 5 | Package Loading | 5-Package-Loading.md | section | parent=- | crates/driver/src/main.rs, crates/load/Cargo.toml, crates/load/src/lib.rs, crates/load/src/overlay.rs, crates/load/src/patterns.rs, crates/load/src/test.rs
- 5.1 | Loader and Package Discovery | 5-Package-Loading/5.1-Loader-and-Package-Discovery.md | leaf | parent=5 | crates/driver/src/main.rs, crates/load/Cargo.toml, crates/load/src/cgo.rs, crates/load/src/lib.rs, crates/load/src/overlay.rs, crates/load/src/patterns.rs, crates/load/src/test.rs, crates/regex/src/lib.rs
- 5.2 | Modules, Vendoring and the Module Cache | 5-Package-Loading/5.2-Modules-Vendoring-and-the-Module-Cache.md | leaf | parent=5 | crates/driver/src/main.rs, crates/load/src/lib.rs, crates/load/src/modules.rs
- 5.3 | Build Tags and File Selection | 5-Package-Loading/5.3-Build-Tags-and-File-Selection.md | leaf | parent=5 | crates/driver/src/main.rs, crates/load/src/cgo.rs, crates/load/src/lib.rs, crates/load/src/overlay.rs, crates/load/src/patterns.rs, crates/load/src/tags.rs, crates/syntax/src/constraint.rs, crates/syntax/src/parser.rs
- 5.4 | cgo Package Processing | 5-Package-Loading/5.4-cgo-Package-Processing.md | leaf | parent=5 | crates/driver/src/main.rs, crates/load/src/cgo.rs, crates/load/src/flags.rs, crates/load/src/lib.rs
- 6 | Type Checker (types2) | 6-Type-Checker-types2.md | section | parent=- | crates/driver/src/main.rs, crates/types2/Cargo.toml, crates/types2/src/check.rs, crates/types2/src/decl.rs, crates/types2/src/errors.rs, crates/types2/src/lib.rs, crates/types2/src/mono.rs, crates/types2/src/store.rs, … (+2)
- 6.1 | Checker Core, Objects and Scopes | 6-Type-Checker-types2/6.1-Checker-Core-Objects-and-Scopes.md | leaf | parent=6 | crates/driver/src/main.rs, crates/types2/src/check.rs, crates/types2/src/context.rs, crates/types2/src/errors.rs, crates/types2/src/lib.rs, crates/types2/src/object.rs, crates/types2/src/recording.rs, crates/types2/src/scope.rs, … (+4)
- 6.2 | Declarations, Resolution and Initialization Order | 6-Type-Checker-types2/6.2-Declarations-Resolution-and-Initialization-Order.md | leaf | parent=6 | crates/types2/src/alias.rs, crates/types2/src/check.rs, crates/types2/src/cycles.rs, crates/types2/src/decl.rs, crates/types2/src/initorder.rs, crates/types2/src/labels.rs, crates/types2/src/resolver.rs, crates/types2/src/stmt.rs, … (+4)
- 6.3 | Type Representation and Predicates | 6-Type-Checker-types2/6.3-Type-Representation-and-Predicates.md | leaf | parent=6 | crates/types2/src/alias.rs, crates/types2/src/builtins.rs, crates/types2/src/check.rs, crates/types2/src/gcsizes.rs, crates/types2/src/interface.rs, crates/types2/src/named.rs, crates/types2/src/predicates.rs, crates/types2/src/store.rs, … (+8)
- 6.4 | Type Expressions, Signatures and Method Lookup | 6-Type-Checker-types2/6.4-Type-Expressions-Signatures-and-Method-Lookup.md | leaf | parent=6 | crates/types2/src/call.rs, crates/types2/src/decl.rs, crates/types2/src/instantiate.rs, crates/types2/src/lookup.rs, crates/types2/src/named.rs, crates/types2/src/object.rs, crates/types2/src/resolver.rs, crates/types2/src/signature.rs, … (+3)
- 6.5 | Expressions, Operands and Assignments | 6-Type-Checker-types2/6.5-Expressions-Operands-and-Assignments.md | leaf | parent=6 | crates/types2/src/assignments.rs, crates/types2/src/check.rs, crates/types2/src/const_.rs, crates/types2/src/conversions.rs, crates/types2/src/expr.rs, crates/types2/src/exprstring.rs, crates/types2/src/index.rs, crates/types2/src/literals.rs, … (+4)
- 6.6 | Calls and Builtin Functions | 6-Type-Checker-types2/6.6-Calls-and-Builtin-Functions.md | leaf | parent=6 | crates/types2/src/builtins.rs, crates/types2/src/call.rs, crates/types2/src/errors.rs, crates/types2/src/expr.rs, crates/types2/src/recording.rs, crates/types2/src/types.rs, crates/types2/src/universe.rs
- 6.7 | Statements, Range and Returns | 6-Type-Checker-types2/6.7-Statements-Range-and-Returns.md | leaf | parent=6 | crates/syntax/src/ast.rs, crates/types2/src/builtins.rs, crates/types2/src/call.rs, crates/types2/src/check.rs, crates/types2/src/decl.rs, crates/types2/src/expr.rs, crates/types2/src/labels.rs, crates/types2/src/literals.rs, … (+4)
- 6.8 | Generics: Instantiation, Inference and Unification | 6-Type-Checker-types2/6.8-Generics-Instantiation-Inference-and-Unification.md | leaf | parent=6 | crates/types2/src/call.rs, crates/types2/src/check.rs, crates/types2/src/context.rs, crates/types2/src/infer.rs, crates/types2/src/instantiate.rs, crates/types2/src/mono.rs, crates/types2/src/subst.rs, crates/types2/src/typeparam.rs, … (+3)
- 6.9 | Constant Values and Representation | 6-Type-Checker-types2/6.9-Constant-Values-and-Representation.md | leaf | parent=6 | crates/lower/src/konst.rs, crates/lower/src/lib.rs, crates/types2/src/const_.rs, crates/types2/src/constant.rs, crates/types2/src/conversions.rs, crates/types2/src/expr.rs, crates/types2/src/exprstring.rs, crates/types2/src/isprint.rs, … (+2)
- 7 | gc Compatibility Checks (gccheck) | 7-gc-Compatibility-Checks-gccheck.md | section | parent=- | crates/driver/src/embed.rs, crates/driver/src/main.rs, crates/gccheck/Cargo.toml, crates/gccheck/src/decls.rs, crates/gccheck/src/directives.rs, crates/gccheck/src/lib.rs, crates/gccheck/src/walk.rs, crates/lower/src/stat.rs, … (+2)
- 7.1 | Directives, Linknames and Embed Patterns | 7-gc-Compatibility-Checks-gccheck/7.1-Directives-Linknames-and-Embed-Patterns.md | leaf | parent=7 | crates/driver/src/embed.rs, crates/driver/src/main.rs, crates/gccheck/src/decls.rs, crates/gccheck/src/directives.rs, crates/gccheck/src/lib.rs, crates/gccheck/src/walk.rs, crates/syntax/src/ast.rs, crates/syntax/src/parser.rs, … (+1)
- 7.2 | Type, Size and Frame Limits | 7-gc-Compatibility-Checks-gccheck/7.2-Type-Size-and-Frame-Limits.md | leaf | parent=7 | crates/driver/src/main.rs, crates/gccheck/src/frames.rs, crates/gccheck/src/lib.rs, crates/gccheck/src/notinheap.rs, crates/gccheck/src/sizes.rs, crates/gccheck/src/types.rs
- 8 | Typed Intermediate Representation (TIR) | 8-Typed-Intermediate-Representation-TIR.md | section | parent=- | crates/driver/src/main.rs, crates/tir/Cargo.toml, crates/tir/src/lib.rs, crates/tir/src/scc.rs, crates/tir/src/types.rs, crates/tir/src/visit.rs
- 8.1 | Program, Functions and Statements | 8-Typed-Intermediate-Representation-TIR/8.1-Program-Functions-and-Statements.md | leaf | parent=8 | crates/driver/src/main.rs, crates/emit/src/expr.rs, crates/emit/src/stmt.rs, crates/escape/src/lib.rs, crates/escape/src/variant.rs, crates/inline/src/devirt.rs, crates/inline/src/lib.rs, crates/lower/src/call.rs, … (+2)
- 8.2 | Interned Concrete Types | 8-Typed-Intermediate-Representation-TIR/8.2-Interned-Concrete-Types.md | leaf | parent=8 | crates/lower/src/types.rs, crates/tir/src/lib.rs, crates/tir/src/types.rs
- 8.3 | Traversal and Call-Graph Components | 8-Typed-Intermediate-Representation-TIR/8.3-Traversal-and-Call-Graph-Components.md | leaf | parent=8 | crates/escape/src/lib.rs, crates/inline/src/devirt.rs, crates/inline/src/lib.rs, crates/tir/src/lib.rs, crates/tir/src/scc.rs, crates/tir/src/visit.rs, design/o3/07-range-func-iterators.md
- 9 | Lowering to TIR | 9-Lowering-to-TIR.md | section | parent=- | crates/driver/src/goasm.rs, crates/driver/src/main.rs, crates/lower/Cargo.toml, crates/lower/src/lib.rs, crates/lower/src/link.rs, crates/lower/src/rangefunc.rs, crates/lower/src/stat.rs, crates/lower/src/types.rs
- 9.1 | Lowering Driver and Package Functions | 9-Lowering-to-TIR/9.1-Lowering-Driver-and-Package-Functions.md | leaf | parent=9 | crates/driver/src/main.rs, crates/lower/src/konst.rs, crates/lower/src/lib.rs, crates/lower/src/link.rs, crates/lower/src/types.rs
- 9.2 | Type Translation and Method Sets | 9-Lowering-to-TIR/9.2-Type-Translation-and-Method-Sets.md | leaf | parent=9 | crates/lower/src/expr.rs, crates/lower/src/lib.rs, crates/lower/src/types.rs, crates/tir/src/lib.rs, crates/tir/src/types.rs
- 9.3 | Expressions and Builtins | 9-Lowering-to-TIR/9.3-Expressions-and-Builtins.md | leaf | parent=9 | crates/lower/src/builtin.rs, crates/lower/src/call.rs, crates/lower/src/expr.rs, crates/lower/src/konst.rs, crates/lower/src/lib.rs, crates/lower/src/stmt.rs, crates/tir/src/lib.rs, crates/types2/src/types.rs
- 9.4 | Calls, Closures, go and defer | 9-Lowering-to-TIR/9.4-Calls-Closures-go-and-defer.md | leaf | parent=9 | crates/lower/src/call.rs, crates/lower/src/expr.rs, crates/lower/src/lib.rs, crates/lower/src/link.rs, crates/lower/src/stmt.rs, crates/lower/src/types.rs, crates/tir/src/lib.rs, crates/tir/src/types.rs
- 9.5 | Statements and Range-over-Func | 9-Lowering-to-TIR/9.5-Statements-and-Range-over-Func.md | leaf | parent=9 | crates/emit/src/stmt.rs, crates/lower/src/call.rs, crates/lower/src/lib.rs, crates/lower/src/rangefunc.rs, crates/lower/src/stmt.rs, crates/tir/src/lib.rs
- 9.6 | Static Initialization and Linknames | 9-Lowering-to-TIR/9.6-Static-Initialization-and-Linknames.md | leaf | parent=9 | crates/emit/src/lib.rs, crates/emit/src/units.rs, crates/lower/src/call.rs, crates/lower/src/lib.rs, crates/lower/src/link.rs, crates/lower/src/stat.rs, crates/rt/src/lib.rs, crates/syntax/src/ast.rs, … (+1)
- 10 | TIR Optimizations | 10-TIR-Optimizations.md | section | parent=- | crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/escape/Cargo.toml, crates/escape/src/graph.rs, crates/escape/src/lib.rs, crates/escape/src/variant.rs, crates/inline/Cargo.toml, crates/inline/src/bounds.rs, … (+6)
- 10.1 | Inlining | 10-TIR-Optimizations/10.1-Inlining.md | leaf | parent=10 | crates/driver/src/main.rs, crates/emit/src/stmt.rs, crates/inline/Cargo.toml, crates/inline/src/devirt.rs, crates/inline/src/lib.rs, crates/pgo/src/lib.rs, crates/tir/src/lib.rs, crates/tir/src/scc.rs, … (+1)
- 10.2 | Devirtualization | 10-TIR-Optimizations/10.2-Devirtualization.md | leaf | parent=10 | crates/driver/src/main.rs, crates/emit/src/defers.rs, crates/escape/src/lib.rs, crates/inline/src/devirt.rs, crates/inline/src/lib.rs, crates/tir/src/lib.rs
- 10.3 | Bounds-Check-Free Loop Splitting | 10-TIR-Optimizations/10.3-Bounds-Check-Free-Loop-Splitting.md | leaf | parent=10 | crates/driver/src/main.rs, crates/emit/src/expr.rs, crates/inline/src/bounds.rs, crates/inline/src/lib.rs, crates/tir/src/lib.rs, crates/tir/src/visit.rs
- 10.4 | Escape Analysis | 10-TIR-Optimizations/10.4-Escape-Analysis.md | leaf | parent=10 | crates/driver/src/main.rs, crates/escape/Cargo.toml, crates/escape/src/graph.rs, crates/escape/src/lib.rs, crates/escape/src/variant.rs, crates/tir/src/lib.rs, crates/tir/src/scc.rs
- 10.5 | Caller-Allocated Result Variants | 10-TIR-Optimizations/10.5-Caller-Allocated-Result-Variants.md | leaf | parent=10 | crates/emit/src/expr.rs, crates/emit/src/lib.rs, crates/escape/src/graph.rs, crates/escape/src/lib.rs, crates/escape/src/variant.rs, crates/tir/src/lib.rs
- 10.6 | Profile-Guided Optimization | 10-TIR-Optimizations/10.6-Profile-Guided-Optimization.md | leaf | parent=10 | crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/emit/src/stmt.rs, crates/inline/src/devirt.rs, crates/inline/src/lib.rs, crates/pgo/Cargo.toml, crates/pgo/src/inflate.rs, crates/pgo/src/lib.rs
- 11 | Code Generation (emit) | 11-Code-Generation-emit.md | section | parent=- | crates/driver/src/main.rs, crates/emit/Cargo.toml, crates/emit/src/lib.rs, crates/emit/src/runtime.rs, crates/emit/src/units.rs
- 11.1 | Emitter Core and Function State | 11-Code-Generation-emit/11.1-Emitter-Core-and-Function-State.md | leaf | parent=11 | crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/emit/src/runtime.rs, crates/emit/src/units.rs
- 11.2 | Modules, Static Data and Read-Only Globals | 11-Code-Generation-emit/11.2-Modules-Static-Data-and-Read-Only-Globals.md | leaf | parent=11 | crates/driver/src/main.rs, crates/emit/src/data.rs, crates/emit/src/lib.rs, crates/emit/src/readonly.rs, crates/emit/src/runtime.rs, crates/emit/src/units.rs, crates/tir/src/lib.rs, design/o2/03-read-only-globals.md
- 11.3 | Expression Emission | 11-Code-Generation-emit/11.3-Expression-Emission.md | leaf | parent=11 | crates/emit/src/combine.rs, crates/emit/src/expr.rs, crates/tir/src/lib.rs
- 11.4 | Statement and Control-Flow Emission | 11-Code-Generation-emit/11.4-Statement-and-Control-Flow-Emission.md | leaf | parent=11 | crates/emit/src/lib.rs, crates/emit/src/lifetime.rs, crates/emit/src/stmt.rs, crates/tir/src/lib.rs
- 11.5 | Runtime Calls, Allocation and Write Barriers | 11-Code-Generation-emit/11.5-Runtime-Calls-Allocation-and-Write-Barriers.md | leaf | parent=11 | crates/emit/src/barrier.rs, crates/emit/src/intrinsics.ll, crates/emit/src/intrinsics_v3.ll, crates/emit/src/lib.rs, crates/emit/src/rtype.rs, crates/emit/src/runtime.rs, crates/emit/src/units.rs, crates/rt/src/gc.rs
- 11.6 | Defers, Variable Lifetimes and Liveness | 11-Code-Generation-emit/11.6-Defers-Variable-Lifetimes-and-Liveness.md | leaf | parent=11 | crates/emit/src/defers.rs, crates/emit/src/lib.rs, crates/emit/src/lifetime.rs, crates/emit/src/liveness.rs, crates/emit/src/stmt.rs, crates/escape/src/lib.rs, crates/tir/src/lib.rs, design/o2/01-defers.md
- 11.7 | Type Descriptors and Itabs | 11-Code-Generation-emit/11.7-Type-Descriptors-and-Itabs.md | leaf | parent=11 | crates/emit/src/expr.rs, crates/emit/src/lib.rs, crates/emit/src/rtype.rs, crates/emit/src/stmt.rs, crates/lower/src/link.rs, crates/rt/src/lib.rs, crates/rt/src/os.rs, crates/tir/src/lib.rs, … (+2)
- 11.8 | Dynamic Calls for reflect | 11-Code-Generation-emit/11.8-Dynamic-Calls-for-reflect.md | leaf | parent=11 | crates/emit/src/calls.rs, crates/emit/src/lib.rs, crates/emit/src/rtype.rs, crates/load/src/overlay.rs, crates/rt/src/panic.rs, design/03-codegen.md, design/06-stdlib.md, overlay/internal/abi/abi_amd64.go, … (+1)
- 12 | LLVM Backend | 12-LLVM-Backend.md | section | parent=- | crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/llvm/Cargo.toml, crates/llvm/build.rs, crates/llvm/examples/compile.rs, crates/llvm/src/keep.rs, crates/llvm/src/late.rs, crates/llvm/src/lib.rs, … (+1)
- 12.1 | LLVM Interface and Target Levels | 12-LLVM-Backend/12.1-LLVM-Interface-and-Target-Levels.md | leaf | parent=12 | crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/llvm/build.rs, crates/llvm/examples/compile.rs, crates/llvm/src/lib.rs, crates/rt/src/level.rs, crates/rt/src/lib.rs
- 12.2 | Post-Optimization Passes: Late Changes and Keep-Alive | 12-LLVM-Backend/12.2-Post-Optimization-Passes-Late-Changes-and-Keep-Alive.md | leaf | parent=12 | crates/emit/src/barrier.rs, crates/emit/src/lib.rs, crates/emit/src/runtime.rs, crates/llvm/src/keep.rs, crates/llvm/src/late.rs, crates/llvm/src/lib.rs, crates/rt/src/bytealg.rs, design/00-overview.md
- 13 | Runtime (crates/rt) | 13-Runtime-crates-rt.md | section | parent=- | crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/lower/src/link.rs, crates/rt/Cargo.toml, crates/rt/src/lib.rs, crates/rt/src/proc.rs, crates/rt/src/runtime2.rs, overlay/runtime/proc.go, … (+1)
- 13.1 | Runtime Entry, OS Services and Printing | 13-Runtime-crates-rt/13.1-Runtime-Entry-OS-Services-and-Printing.md | leaf | parent=13 | crates/emit/src/lib.rs, crates/emit/src/stmt.rs, crates/lower/src/link.rs, crates/rt/src/asm.rs, crates/rt/src/getrandom.rs, crates/rt/src/level.rs, crates/rt/src/lib.rs, crates/rt/src/lock.rs, … (+10)
- 13.2 | Scheduler Data Structures | 13-Runtime-crates-rt/13.2-Scheduler-Data-Structures.md | leaf | parent=13 | crates/emit/src/runtime.rs, crates/rt/src/proc.rs, crates/rt/src/runtime2.rs, crates/rt/src/stack.rs, overlay/runtime/proc.go, overlay/runtime/rt.go, overlay/runtime/runtime2_dyigo.go
- 13.3 | Goroutine Scheduler | 13-Runtime-crates-rt/13.3-Goroutine-Scheduler.md | leaf | parent=13 | crates/rt/src/asm.rs, crates/rt/src/lock.rs, crates/rt/src/proc.rs, crates/rt/src/runtime2.rs, crates/rt/src/stack.rs, overlay/runtime/proc.go
- 13.4 | Goroutine Stacks and Context Switches | 13-Runtime-crates-rt/13.4-Goroutine-Stacks-and-Context-Switches.md | leaf | parent=13 | crates/emit/src/runtime.rs, crates/rt/src/asm.rs, crates/rt/src/lib.rs, crates/rt/src/lock.rs, crates/rt/src/proc.rs, crates/rt/src/runtime2.rs, crates/rt/src/stack.rs, crates/rt/src/symtab.rs
- 13.5 | Defer, Panic and Recover | 13-Runtime-crates-rt/13.5-Defer-Panic-and-Recover.md | leaf | parent=13 | crates/emit/src/lib.rs, crates/emit/src/runtime.rs, crates/emit/src/stmt.rs, crates/lower/src/link.rs, crates/rt/src/cgo.rs, crates/rt/src/lib.rs, crates/rt/src/panic.rs, crates/rt/src/runtime2.rs, … (+7)
- 13.6 | Garbage Collector Integration | 13-Runtime-crates-rt/13.6-Garbage-Collector-Integration.md | leaf | parent=13 | crates/emit/src/barrier.rs, crates/emit/src/lib.rs, crates/emit/src/runtime.rs, crates/load/src/overlay.rs, crates/lower/src/link.rs, crates/rt/src/gc.rs, crates/rt/src/lib.rs, crates/rt/src/proc.rs, … (+6)
- 13.7 | Symbol Tables and Tracebacks | 13-Runtime-crates-rt/13.7-Symbol-Tables-and-Tracebacks.md | leaf | parent=13 | crates/rt/src/symtab.rs, overlay/runtime/panic.go, overlay/runtime/rt.go, overlay/runtime/symtab.go
- 13.8 | Signal Handling | 13-Runtime-crates-rt/13.8-Signal-Handling.md | leaf | parent=13 | crates/driver/src/main.rs, crates/emit/src/lib.rs, crates/lower/src/link.rs, crates/rt/src/cgo.rs, crates/rt/src/lib.rs, crates/rt/src/panic.rs, crates/rt/src/proc.rs, crates/rt/src/runtime2.rs, … (+7)
- 13.9 | Network Poller, Timers and Tracing Stubs | 13-Runtime-crates-rt/13.9-Network-Poller-Timers-and-Tracing-Stubs.md | leaf | parent=13 | crates/load/src/overlay.rs, crates/rt/src/netpoll.rs, crates/rt/src/os.rs, crates/rt/src/proc.rs, crates/rt/src/runtime2.rs, overlay/MANIFEST, overlay/runtime/netpoll_dyigo.go, overlay/runtime/proc.go, … (+4)
- 13.10 | cgo Calls Between Go and C | 13-Runtime-crates-rt/13.10-cgo-Calls-Between-Go-and-C.md | leaf | parent=13 | crates/lower/src/link.rs, crates/rt/src/asm.rs, crates/rt/src/cgo.rs, crates/rt/src/lib.rs, crates/rt/src/panic.rs, crates/rt/src/proc.rs, crates/rt/src/runtime2.rs, crates/rt/src/signal.rs, … (+5)
- 13.11 | Runtime Types, Interfaces, Maps and Strings | 13-Runtime-crates-rt/13.11-Runtime-Types-Interfaces-Maps-and-Strings.md | leaf | parent=13 | crates/emit/src/expr.rs, crates/emit/src/rtype.rs, crates/emit/src/runtime.rs, crates/emit/src/stmt.rs, crates/lower/src/link.rs, crates/rt/src/iface.rs, crates/rt/src/lib.rs, crates/rt/src/os.rs, … (+5)
- 13.12 | Accelerated Primitives: Crypto, CRC, Memory and Randomness | 13-Runtime-crates-rt/13.12-Accelerated-Primitives-Crypto-CRC-Memory-and-Randomness.md | leaf | parent=13 | crates/emit/src/intrinsics.ll, crates/emit/src/runtime.rs, crates/llvm/src/late.rs, crates/rt/src/aes.rs, crates/rt/src/bytealg.rs, crates/rt/src/chacha8.rs, crates/rt/src/crc32.rs, crates/rt/src/getrandom.rs, … (+12)
- 14 | Standard Library Overlay | 14-Standard-Library-Overlay.md | section | parent=- | crates/driver/src/main.rs, crates/load/src/lib.rs, crates/load/src/overlay.rs, crates/load/src/tags.rs, overlay/MANIFEST
- 14.1 | Overlay Mechanism and MANIFEST | 14-Standard-Library-Overlay/14.1-Overlay-Mechanism-and-MANIFEST.md | leaf | parent=14 | crates/driver/src/main.rs, crates/load/src/lib.rs, crates/load/src/overlay.rs, crates/load/src/test.rs, overlay/MANIFEST, overlay/internal/buildcfg/zbootstrap.go, overlay/internal/runtime/sys/zversion.go, overlay/runtime/gc_dyigo.go
- 14.2 | Assembly Replacements in Crypto and Hashing | 14-Standard-Library-Overlay/14.2-Assembly-Replacements-in-Crypto-and-Hashing.md | leaf | parent=14 | crates/emit/src/intrinsics.ll, crates/load/src/lib.rs, crates/load/src/overlay.rs, crates/load/src/tags.rs, crates/rt/src/aes.rs, crates/rt/src/bytealg.rs, crates/rt/src/chacha8.rs, crates/rt/src/crc32.rs, … (+18)
- 14.3 | CPU Detection, ABI and System Call Shims | 14-Standard-Library-Overlay/14.3-CPU-Detection-ABI-and-System-Call-Shims.md | leaf | parent=14 | crates/driver/src/main.rs, crates/emit/src/intrinsics.ll, crates/escape/src/lib.rs, crates/gccheck/src/directives.rs, crates/inline/src/lib.rs, crates/load/src/overlay.rs, crates/lower/src/call.rs, crates/lower/src/link.rs, … (+12)
- 14.4 | Testing Package Support | 14-Standard-Library-Overlay/14.4-Testing-Package-Support.md | leaf | parent=14 | crates/driver/src/main.rs, crates/driver/src/test.rs, crates/load/src/cgo.rs, crates/load/src/lib.rs, crates/load/src/overlay.rs, crates/load/src/test.rs, overlay/MANIFEST, overlay/testing/internal/testdeps/corpus.go, … (+1)
- 15 | Official Test Runner (dyigo-testdir) | 15-Official-Test-Runner-dyigo-testdir.md | section | parent=- | crates/regex/src/lib.rs, crates/testdir/Cargo.toml, crates/testdir/src/errorcheck.rs, crates/testdir/src/main.rs, crates/testdir/src/recipe.rs, crates/testdir/src/run.rs, crates/testdir/src/typesdata.rs
- 15.1 | Test Selection and Recipes | 15-Official-Test-Runner-dyigo-testdir/15.1-Test-Selection-and-Recipes.md | leaf | parent=15 | crates/load/src/tags.rs, crates/syntax/src/constraint.rs, crates/testdir/Cargo.toml, crates/testdir/src/main.rs, crates/testdir/src/recipe.rs, crates/testdir/src/run.rs, tests/not-applicable.txt
- 15.2 | Running Tests and errorcheck Verification | 15-Official-Test-Runner-dyigo-testdir/15.2-Running-Tests-and-errorcheck-Verification.md | leaf | parent=15 | crates/testdir/src/errorcheck.rs, crates/testdir/src/main.rs, crates/testdir/src/recipe.rs, crates/testdir/src/run.rs, crates/testdir/src/typesdata.rs
- 15.3 | Type Checker Test Suites | 15-Official-Test-Runner-dyigo-testdir/15.3-Type-Checker-Test-Suites.md | leaf | parent=15 | Cargo.toml, crates/load/src/tags.rs, crates/testdir/src/main.rs, crates/testdir/src/recipe.rs, crates/testdir/src/run.rs, crates/testdir/src/typesdata.rs
- 15.4 | Regular Expression Matcher | 15-Official-Test-Runner-dyigo-testdir/15.4-Regular-Expression-Matcher.md | leaf | parent=15 | crates/load/Cargo.toml, crates/load/src/cgo.rs, crates/regex/Cargo.toml, crates/regex/src/lib.rs, crates/testdir/Cargo.toml, crates/testdir/src/errorcheck.rs, crates/testdir/src/typesdata.rs
- 16 | Glossary | 16-Glossary.md | leaf | parent=- | README.md, crates/emit/src/lib.rs, crates/escape/src/lib.rs, crates/rt/src/lib.rs, crates/tir/src/lib.rs

## Output contract — RETURN THE JSON AS YOUR ANSWER

Return a single JSON object as your answer to this task (the packet's
result). Do not write any file.

Schema (every key optional; use empty lists when nothing applies):

```json
{
  "related": [{"id": "4.2", "reason": "documents Parse(), whose signature changed"}],
  "assign": [{"file": "internal/parser/lexer_util.go", "page": "4.1"}],
  "new_pages": [{"parent": "4", "title": "Error Recovery", "slug": "error-recovery",
                  "kind": "leaf", "sources": ["internal/parser/recover.go"]}],
  "remove": [{"id": "7.3", "reason": "the whole subsystem was deleted"}]
}
```

- `related`: existing pages (ids from the catalog) NOT already selected
  whose content is made stale by the change. Give a concrete reason.
- `assign`: new/uncovered files that an existing page should cover (that
  page gets refreshed and the file added to its sources). Prefer this over
  a new page when the file extends an existing component.
- `new_pages`: only for genuinely new subsystems/components no page covers.
  `parent` is an existing page id or `null` for a new top-level page
  (depth ≤3 overall, so the parent id has at most one dot). `kind` is
  `leaf` or `section`. `sources` are repo-relative paths of existing files.
  `slug` is optional: an ASCII kebab-case English slug used for the page's
  file name (e.g. `error-recovery`); when omitted it is derived from the
  title. Do not give ids or full file names — they are assigned
  automatically.
- `remove`: pages whose entire subject was deleted from the repository.
- Documentation, config and test-data changes rarely warrant anything
  beyond the already-selected pages. When in doubt, leave it out.

Return JSON only — no commentary before or after it.
