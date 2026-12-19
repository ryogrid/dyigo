# Official Test Runner (dyigo-testdir)

<details>
<summary>Relevant source files</summary>

- [`crates/testdir/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/testdir/Cargo.toml)
- [`crates/testdir/src/main.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/testdir/src/main.rs)
- [`crates/testdir/src/recipe.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/testdir/src/recipe.rs)
- [`crates/testdir/src/run.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/testdir/src/run.rs)
- [`crates/testdir/src/errorcheck.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/testdir/src/errorcheck.rs)
- [`crates/testdir/src/typesdata.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/testdir/src/typesdata.rs)
- [`crates/regex/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/regex/src/lib.rs)

</details>

`dyigo-testdir` is a standalone binary crate (`crates/testdir`) that measures dyigo against Go's own test corpus. In its default mode it enumerates every `*.go` test in 14 directories of `reference/go/test`, reads each test's *execution recipe* (the first comment line, e.g. `// errorcheck -0 -lang=go1.17`), and drives the separately built `dyigo` executable (`dyigo check` / `dyigo build`) to reproduce what Go's `src/cmd/internal/testdir/testdir_test.go` does. With `--typesdata` it instead runs the type checker's data-driven suites (`internal/types/testdata/...` and `cmd/compile/internal/types2/testdata/local`) in-process against the `dyigo-types2` library, each test in a child process of itself. The module header of `main.rs` names `testdir_test.go` as the oracle.

Control enters through `crates/testdir/src/main.rs:main` with command-line flags and optional test-name filters; it leaves as a per-test verdict listing, a per-kind summary table, and an exit status that can enforce a *ratchet* file (a list of tests that must keep passing) or update it. The crate depends only on `dyigo-syntax`, `dyigo-load`, `dyigo-types2` and `dyigo-regex` (`crates/testdir/Cargo.toml`); code generation is exercised only indirectly, through the `dyigo` binary it spawns.

## Components

- [15.1 Test Selection and Recipes](15-Official-Test-Runner-dyigo-testdir/15.1-Test-Selection-and-Recipes.md) — `main.rs` option parsing, test enumeration and filtering, the `tests/not-applicable.txt` list, the worker pool and the report/ratchet; `recipe.rs` turning a recipe comment into a `Recipe` or an early `Verdict`.
- [15.2 Running Tests and errorcheck Verification](15-Official-Test-Runner-dyigo-testdir/15.2-Running-Tests-and-errorcheck-Verification.md) — `run.rs` executing each recipe action through the `dyigo` command with timeouts, comparing program output with `.out` files; `errorcheck.rs` matching compiler diagnostics against `// ERROR "regexp"` comments.
- [15.3 Type Checker Test Suites](15-Official-Test-Runner-dyigo-testdir/15.3-Type-Checker-Test-Suites.md) — `typesdata.rs`: the `--typesdata` mode, child-process isolation, and matching `/* ERROR */` / `/* ERRORx */` comments against `dyigo_types2::Checker` errors.
- [15.4 Regular Expression Matcher](15-Official-Test-Runner-dyigo-testdir/15.4-Regular-Expression-Matcher.md) — `crates/regex`: a small NFA-simulating matcher for Go `regexp` syntax, used by both error-matching paths.

## Subsystem diagram

```mermaid
flowchart TD
    CLI["dyigo-testdir args"] --> MAIN["main.rs: options() and main()"]
    MAIN --> FILES["main.rs: test_files() over DIRS"]
    MAIN --> TLIST["typesdata.rs: list() over SUITES"]
    MAIN --> NA["main.rs: not_applicable()"]
    NAFILE["tests/not-applicable.txt"] --> NA
    FILES --> RT["main.rs: run_test()"]
    RT --> RECIPE["recipe.rs: Recipe::parse()"]
    RECIPE --> RUN["run.rs: Test::run()"]
    RUN --> DYIGO["dyigo check / dyigo build"]
    RUN --> EC["errorcheck.rs: check()"]
    RUN --> EXE["built program vs .out file"]
    TLIST --> TRUN["typesdata.rs: run()"]
    TRUN --> CHILD["typesdata.rs: child() via --typesdata-child"]
    CHILD --> CHECKER["dyigo_types2::Checker"]
    CHILD --> ME["typesdata.rs: match_errors()"]
    EC --> REGEX["dyigo_regex::Regex"]
    ME --> REGEX
    RUN --> REPORT["main.rs: report()"]
    TRUN --> REPORT
    REPORT --> RATCHET["--ratchet / --update file"]
```

The `dyigo` box is the driver described in [3 The dyigo Command (Driver)](3-The-dyigo-Command-Driver.md); the `Checker` box is [6 Type Checker (types2)](6-Type-Checker-types2.md).

## Data flow

1. **Options.** `crates/testdir/src/main.rs:options` reads `-v`, `-j`, `--typesdata`, `--kind`, `--ratchet`, `--update`, `--dyigo` and positional test words into `Options`. The default compiler is the `dyigo` file next to the running executable; the default job count is `available_parallelism()`. The hidden `--typesdata-child` flag never returns: it calls `typesdata::child` directly.
2. **Enumeration.** `main.rs:main` locates the repository root from `CARGO_MANIFEST_DIR`, then lists tests either with `main.rs:test_files` (non-hidden `.go` files in the `DIRS` array under `reference/go/test`) or `typesdata::list` (entries of the `SUITES` directories under `reference/go/src`). An empty list aborts with a hint to initialise the git submodule.
3. **Filtering.** Positional words select a test by exact name or, otherwise, by substring. `main.rs:not_applicable` parses `tests/not-applicable.txt` into a name-to-reason map; listed tests short-circuit to `Verdict::NA` before their recipe is read.
4. **Worker pool.** `main` spawns `jobs` scoped threads that pull indices from a shared `AtomicUsize` and push `TestResult`s into a `Mutex<Vec<_>>`. Each test gets its own scratch directory under a per-process temp directory.
5. **Recipe.** `main.rs:run_test` calls `recipe.rs:Recipe::parse`. An `Err((Verdict, String))` (build constraint not satisfied, `asmcheck`, `skip`, gc-only or unknown flag) becomes the result directly. `--kind` filtering happens here, using `recipe::action` when the recipe did not parse, and returns `None` for unselected kinds.
6. **Execution.** `run.rs:Test::run` dispatches on `Recipe::action` (`errorcheck`, `compile`, `compiledir`, `errorcheckdir`, `run`, `build`, ...), invoking `dyigo check` or `dyigo build` with `-I path=files` for sibling packages of a `x.dir` directory. A crash, signal, timeout or `: unsupported: ` message in the compiler output is classified before output is compared. Error-checking actions hand the output to `errorcheck.rs:check`; run actions execute the program and compare with the test's `.out` file.
7. **Type checker mode.** `typesdata.rs:run` re-executes the current binary with `--typesdata-child`; the child (`typesdata.rs:child`) runs `check_package` on a 256 MiB stack and reports by exit code (0 pass, 1 fail, 3 skipped, 101 panic).
8. **Retry and report.** Results that failed with a `timeout` reason (non-typesdata only) are run again alone and announced with a `timeout` line. `main.rs:report` prints failures (or every test with `-v`), a per-kind table of `pass/fail/unsupported/skipped/na`, then enforces `--ratchet` (exit 1 listing regressions) and merges new passes into `--update`. In `--typesdata` mode `main.rs:check_known_failures` additionally requires every test outside the (currently empty) `TYPESDATA_FAILURES` list to pass.

```mermaid
sequenceDiagram
    participant M as "main.rs"
    participant R as "recipe.rs"
    participant T as "run.rs Test"
    participant D as "dyigo binary"
    participant E as "errorcheck.rs"
    M->>R: "Recipe::parse(src)"
    R-->>M: "Recipe or (Verdict, why)"
    M->>T: "Test::run()"
    T->>D: "dyigo check or build with flags and -I"
    D-->>T: "exit status and output"
    T->>E: "check(out, want_auto, sources)"
    E-->>T: "Ok or list of differences"
    T-->>M: "(Verdict, why)"
    M->>M: "report() and ratchet"
```

## Shared data types

`crates/testdir/src/recipe.rs:Verdict` is the outcome vocabulary shared by every component, including `typesdata.rs` and the report columns:

```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Pass,
    Fail,
    /// The compiler or this runner says that it lacks something.
    Unsupported,
    /// Excluded by the test itself.
    Skip,
    /// Not meaningful for a compiler other than gc.
    NA,
}
```

`Unsupported` comes either from a recipe flag dyigo has no mapping for or from a compiler message containing `: unsupported: `; `NA` comes from `not-applicable.txt`, `asmcheck`, or gc-specific flags; `Skip` from unsatisfied build constraints or the `skip` recipe.

`crates/testdir/src/recipe.rs:Recipe` is what `recipe.rs` hands to `run.rs`:

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub action: String,
    pub want_error: bool,
    pub want_auto: bool,
    /// Every file of a directory is a package of its own.
    pub single_file_pkgs: bool,
    pub timeout: Option<u64>,
    pub go_mod_version: String,
    /// For the environment of the program.
    pub godebug: Vec<String>,
    /// For dyigo.
    pub flags: Vec<String>,
    /// More source files, as `go run` takes them from its arguments.
    pub files: Vec<String>,
    /// For the program.
    pub args: Vec<String>,
}
```

`action` is the first recipe word and doubles as the test's *kind* in the report. `want_error` is set by the `errorcheck*` actions and toggled by `-1`/`-0`; `want_auto` only by `errorcheckwithauto`. `flags` holds only compiler flags classified as passed through; `timeout` (from `-t`) overrides the default compile/run limits in `run.rs` (`COMPILE_SECS` 180, `RUN_SECS` 30). `godebug` becomes the program's `GODEBUG` environment variable.

`crates/testdir/src/main.rs:Options` and `main.rs:TestResult` carry configuration and results inside `main.rs`:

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

struct TestResult {
    name: String,
    kind: String,
    verdict: Verdict,
    why: String,
}
```

`TestResult::kind` is the recipe action, `"individual"` for not-applicable entries, or the suite directory name in `--typesdata` mode; `why` is the explanation printed next to non-passing tests (first line only unless `-v`).

`crates/testdir/src/run.rs:Test` binds one test to its execution context:

```rust
pub struct Test<'a> {
    pub dyigo: &'a Path,
    /// reference/go/test
    pub dir: &'a Path,
    /// Relative to `dir`.
    pub name: &'a str,
    /// A directory for this test, which does not exist yet.
    pub tmp: &'a Path,
    pub recipe: &'a Recipe,
}
```

`tmp` must not exist yet: `Test::run` creates it and removes it afterwards, so concurrent workers never share scratch space.

## Key design decisions

- **The `dyigo` command is a black box.** The default mode does not link the compiler crates for compilation; it spawns the `dyigo` executable, so the suite tests the real driver end to end. Only `dyigo-syntax` is used directly, to parse files in `run.rs` and decide whether a `compile` test has a complete `main` worth building.
- **Recipe flags are classified, not ignored.** `recipe.rs` maps each gc flag to pass-through, ignore, not-applicable, or (by absence) unsupported, so the summary separates "dyigo is wrong" from "this test cannot apply to dyigo".
- **Isolation for the type checker.** Each `--typesdata` test runs in a child process with a timeout, so a panic, stack overflow or hang in `types2` fails only that test; the panic hook exits with 101 instead of aborting to avoid core dumps.
- **Timeouts are retried.** Since a timeout under full parallelism may only mean a busy machine, such failures are re-run alone and always reported.
- **Ratchet-based progress.** `--ratchet` turns the run into a regression gate, and `--update` grows the passing list; the type-checker suites instead require all tests to pass outside an explicit known-failures list.
- **Own regex engine.** Expected-error patterns use Go `regexp` syntax; `crates/regex` implements the needed subset as a linear-time NFA simulation that only answers whether a match exists.

Sources:
- crates/testdir/Cargo.toml
- crates/testdir/src/main.rs
- crates/testdir/src/recipe.rs
- crates/testdir/src/run.rs
- crates/testdir/src/errorcheck.rs
- crates/testdir/src/typesdata.rs
- crates/regex/src/lib.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `1bcf467c9`</sub>
