# Testing, Tools and Auxiliary Crates

<details>
<summary>Relevant source files</summary>

- [`crates/testdir/src/main.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/testdir/src/main.rs)
- [`design/07-testing.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/07-testing.md)

</details>

dyigo is measured against the official Go test suites in the pinned
`reference/go` tree rather than against a home-grown test corpus. The centre
of this section is `crates/testdir`, a Rust port of the oracle's
`cmd/internal/testdir/testdir_test.go` that runs the `test/**` programs and
the type-checker suites and reports one verdict per test. Around it sit the
supporting pieces: tooling that builds and diffs against the oracle toolchain
(the official Go built from `reference/go`, used as ground truth), two small
auxiliary crates that exist only because the compiler and runtime need them
(a regex matcher and a PGO profile reader), and a benchmark harness for
comparing dyigo-built and gc-built programs. `design/07-testing.md` is the
design record for the testing strategy; this page orients the reader and
links to the details.

The main measure of progress is a ratchet: `tests/expected-pass.txt` lists
tests that must pass, a listed test that stops passing fails the run, and
newly passing tests are added by the commit that makes them pass
(`design/07-testing.md:56`). The pass count quoted in `TODO.md` always comes
from that file.

## Components

- [14.1 dyigo-testdir: Running the Official Tests](14-Testing-Tools-and-Auxiliary-Crates/14.1-dyigo-testdir-Running-the-Official-Tests.md)
  — the test runner itself: recipe parsing, execution, error checking, and
  the `--typesdata` mode for the type-checker suites.
- [14.2 Oracle Tooling and CI](14-Testing-Tools-and-Auxiliary-Crates/14.2-Oracle-Tooling-and-CI.md)
  — building the oracle toolchain, recording and comparing behaviour against
  it (escape decisions, write barriers), and the CI workflow.
- [14.3 Regex Matcher and PGO Profiles](14-Testing-Tools-and-Auxiliary-Crates/14.3-Regex-Matcher-and-PGO-Profiles.md)
  — the `crates/regex` matcher and the `crates/pgo` profile reader, the two
  auxiliary crates with no counterpart in the compiler pipeline.
- [14.4 Benchmark Harness (TPC-H Tools)](14-Testing-Tools-and-Auxiliary-Crates/14.4-Benchmark-Harness-TPC-H-Tools.md)
  — the `tools/tpch/` scripts for paired performance comparisons.

## Subsystem diagram

```mermaid
flowchart TD
    REF["reference/go (pinned oracle tree)"]
    TD["crates/testdir dyigo-testdir"]
    DY["dyigo compiler binary"]
    NA["tests/not-applicable.txt"]
    RATCHET["tests/expected-pass.txt ratchet"]
    TOOLS["tools/ oracle and comparison scripts"]
    CI[".github/workflows/ci.yml"]
    REGEX["crates/regex"]
    PGO["crates/pgo"]
    TPCH["tools/tpch benchmark harness"]
    REF -->|"test programs and typesdata suites"| TD
    NA -->|"NA verdicts with reasons"| TD
    TD -->|"compiles and runs each test"| DY
    TD -->|"checks and updates"| RATCHET
    REF -->|"built into oracle toolchain"| TOOLS
    TOOLS -->|"escape and barrier comparisons"| DY
    CI -->|"runs testdir and comparisons"| TD
    REGEX -->|"pattern matching for the compiler"| DY
    PGO -->|"profile data for the compiler"| DY
    TPCH -->|"paired runs"| DY
```

## Data flow

1. `crates/testdir/src/main.rs:main` resolves the repository root from
   `CARGO_MANIFEST_DIR`, points at `reference/go`, and collects test files
   from the 14 directories in `DIRS` (`.`, `ken`, `chan`, `interface`,
   `internal/runtime/sys`, `syntax`, `dwarf`, `fixedbugs`, `codegen`, `abi`,
   `typeparam`, `typeparam/mdempsky`, `arenas`, `simd`) — the same set the
   oracle uses. With `--typesdata` it instead lists the type-checker suites
   under `reference/go/src` and never invokes the dyigo command.
2. Positional arguments select tests: an argument that exactly names a test
   selects that test, anything else selects tests whose name contains the
   text. `--kind` filters by recipe kind (`run`, `errorcheck`, `rundir`, …).
3. Tests listed in `tests/not-applicable.txt` short-circuit to an `NA`
   verdict carrying the recorded reason; the rest run in parallel across
   `-j` worker threads (default: available parallelism), each in its own
   temporary directory, invoking the dyigo binary found next to the runner
   (or `--dyigo`).
4. A test that fails by timeout is re-run alone after the parallel phase,
   because the timeout may only mean the machine was busy; the re-run is
   always reported, since it can also be a rare hang
   (`crates/testdir/src/main.rs:119`).
5. `report` prints failures (or every test with `-v`), a per-kind table of
   verdict counts, then enforces the ratchet: `--ratchet` exits 1 listing
   regressions, `--update` merges newly passing tests into the file.
   `--typesdata` has no ratchet file — every test must pass except the
   (currently empty) `TYPESDATA_FAILURES` list, and a known failure that
   starts passing is also an error (`check_known_failures`).

The verdict vocabulary is deliberately finer than pass/fail. `UNSUPPORTED`
means the compiler said so itself and is counted separately from `FAIL`;
neither counts as a pass. `SKIP` is the test's own decision, and `NA` requires
an entry with a reason in `tests/not-applicable.txt` (`design/07-testing.md:31`).

Beyond testdir, `design/07-testing.md` records the other levels: `dyigo test`
compiles and runs standard library `*_test.go` suites like `go test`, with its
own ratchet in `tests/expected-std.txt`; differential tests in `tests/diff/`
run programs under both dyigo and the oracle toolchain and compare stdout,
stderr, exit status, and traceback shape; `DYIGO_GCSTRESS=1` forces a
collection at every allocation for the write-barrier tests in `tests/gc/`;
and the LLVM verifier runs on every module in every test.

## Shared data types

`Options` (`crates/testdir/src/main.rs:35`) is the parsed command line that
every part of the runner shares:

```rust
struct Options {
    verbose: bool,
    jobs: usize,
    typesdata: bool,
    kinds: Option<Vec<String>>,
    ratchet: Option<PathBuf>,
    update: Option<PathBuf>,
    dyigo: PathBuf,
    tests: Vec<String>,
}
```

`kinds` is `None` for "all kinds" (the literal `all` in `--kind` is filtered
out, and an empty result collapses back to `None`); `ratchet` and `update`
are the two ratchet-file modes; `dyigo` defaults to the binary next to the
runner executable; `tests` holds the positional selectors.

`TestResult` (`crates/testdir/src/main.rs:46`) is what each worker produces
and what reporting and the ratchet consume:

```rust
struct TestResult {
    name: String,
    kind: String,
    verdict: Verdict,
    why: String,
}
```

`name` is the test path relative to `reference/go/test` (or the typesdata
suite path); `kind` is the recipe action, or the parent directory name in
`--typesdata` mode; `why` is the human-readable reason, whose first line is
shown in non-verbose output and whose ending in `timeout` triggers the solo
re-run. `Verdict` has five variants — `Pass`, `Fail`, `Unsupported`, `Skip`,
`NA` — printed uppercase in the report columns.

## Key design decisions

- **The oracle is pinned, not installed.** Differential tests and comparisons
  use go1.27.4 built from `reference/go`, since an installed Go may be a
  different version (`design/07-testing.md:75`). The runner asserts the test
  list is non-empty and tells the user to initialise the submodule otherwise.
- **Ratchet over percentages.** Progress is a checked-in list of passing
  tests that may only grow; regressions fail the run. The type-checker suites
  are stricter still: all must pass, with known failures named in code and
  their unexpected passing treated as an error.
- **Honest verdicts.** `UNSUPPORTED` (the compiler declined) and `NA` (the
  test does not apply, with a written reason) are never folded into pass or
  fail, so the counts show what is missing rather than hiding it. Tests using
  compiler flags run if the flag means something for dyigo (`-lang`, `-N`,
  `-l`, `-complete`) and are `NA` if the flag is gc-internal.
- **Scale of the corpus.** At go1.27.4 the `test/**` tree holds 1078 `run`
  files (536 with no imports — the main measure of the prototype, needing the
  language and runtime but no standard library), 672 `errorcheck`, 531
  `compile` plus 125 `compiledir`, and 116 `rundir` plus 22 `runoutput`,
  among others (`design/07-testing.md:5`).

See [2 Driver and Build Pipeline](2-Driver-and-Build-Pipeline.md) for the
compiler the runner drives and [13 cgo and the C ABI](13-cgo-and-the-C-ABI.md)
for the cgo test suites mentioned in the design doc.

Sources:
- `crates/testdir/src/main.rs`
- `design/07-testing.md`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
