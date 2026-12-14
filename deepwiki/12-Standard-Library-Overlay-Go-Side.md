# Standard Library Overlay (Go Side)

<details>
<summary>Relevant source files</summary>

- [`crates/load/src/overlay.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/load/src/overlay.rs)
- [`crates/load/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/crates/load/src/lib.rs)
- [`design/06-stdlib.md`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/design/06-stdlib.md)
- [`overlay/MANIFEST`](https://github.com/ryogrid/dyigo/blob/aedea4d373051a8a05104140cbad3b8f8fa35f31/overlay/MANIFEST)

</details>

dyigo compiles the Go standard library from the official Go distribution (`reference/go/src`, the "oracle") unmodified wherever possible. Where the original code cannot work — because it assumes gc's scheduler, allocator entry points, Plan 9 assembly, or generated files that only `cmd/dist` produces — the repository carries a small set of replacement Go files under `overlay/`, laid out by import path (`overlay/runtime`, `overlay/reflect`, `overlay/internal/cpu`, and so on, 43 files in total including `overlay/MANIFEST`). The overlay is applied by the package loader at load time: for a package with import path `p`, a file in `overlay/p` is added to the package or replaces the original file of the same name, and individual declarations in an overlay file replace same-named declarations in the originals, so most adaptations are a few declarations rather than whole-file copies. The submodule itself is never edited (`design/06-stdlib.md`).

The mechanism lives in `crates/load/src/overlay.rs` (111 lines) and is driven from `crates/load/src/lib.rs`; the per-package policy lives in `overlay/MANIFEST`. What enters the subsystem is a package directory in the Go distribution (or, for packages containing assembly, in another module) plus the overlay directory for that import path; what leaves it is an ordinary parsed package — a list of syntax trees — indistinguishable from any other package for the type checker and the rest of the pipeline. The Go-side overlay is only half of the adaptation: the functions it declares without bodies, and the `//go:linkname` targets it references, are implemented by the Rust runtime described in [11 Runtime (dyigo-rt)](11-Runtime-dyigo-rt.md), and resolved by the linker in `crates/lower/src/link.rs`. A reachable function with no implementation anywhere is a build error naming it, so no list of stubs has to be maintained (`design/06-stdlib.md`).

## Components

- [12.1 Overlay Runtime Package](12-Standard-Library-Overlay-Go-Side/12.1-Overlay-Runtime-Package.md) — `overlay/runtime` and `overlay/runtime/cgo`: the parts of package `runtime` that depend on gc's scheduler, allocator entry points and function tables, reimplemented over calls into `rt`, plus the `only` whitelist that selects which original runtime files are kept.
- [12.2 Overlay internal Packages](12-Standard-Library-Overlay-Go-Side/12.2-Overlay-internal-Packages.md) — `overlay/internal/...`: `internal/abi`, `internal/buildcfg`, `internal/bytealg`, `internal/chacha8rand`, `internal/cpu`, `internal/runtime/maps` and `internal/runtime/sys`, the low-level packages that report capabilities, search bytes, and expose register/frame conventions.
- [12.3 Overlay reflect, syscall and Other Packages](12-Standard-Library-Overlay-Go-Side/12.3-Overlay-reflect-syscall-and-Other-Packages.md) — `overlay/reflect`, `overlay/syscall`, `overlay/math`, `overlay/hash/crc32`, `overlay/crypto/...`, `overlay/testing/internal/testdeps`, `overlay/cmd/cgo/...` and the vendored `golang.org/x/...` copies: assembly-free variants and small patches to otherwise unmodified packages.

## Subsystem diagram

```mermaid
flowchart TD
    DIST["Go distribution<br/>reference/go/src"]
    MANIFEST["overlay/MANIFEST<br/>per-package rules"]
    OVERLAY["overlay/p/*.go<br/>replacement files by import path"]
    RULES["crates/load/src/overlay.rs<br/>Rules::read, Rules::get"]
    LIST["crates/load/src/lib.rs<br/>Loader::list"]
    PARSE["crates/load/src/lib.rs<br/>Loader::parse_package"]
    DECL["crates/load/src/overlay.rs<br/>Declared::add, Declared::remove_from"]
    PART["crates/load/src/lib.rs<br/>Part::files"]
    PKG["Package: parsed files<br/>for type checker"]
    RT["crates/rt (dyigo-rt)<br/>rt_* implementations"]
    LINK["crates/lower/src/link.rs<br/>body-less function resolution"]

    MANIFEST --> RULES
    RULES --> PARSE
    DIST --> LIST
    OVERLAY --> LIST
    LIST --> PARSE
    PARSE --> DECL
    DECL --> PART
    PART --> PKG
    PKG --> LINK
    RT --> LINK
```

## Data flow

1. The driver enables the overlay with `crates/load/src/lib.rs:Loader::set_overlay`, which parses `overlay/MANIFEST` via `crates/load/src/overlay.rs:Rules::read` and remembers the overlay directory. Without this call the loader has no overlay and no rules.
2. When a package is found, `Loader::parse_package` looks up its rule with `crates/load/src/overlay.rs:Rules::get`. Rules apply to standard-library packages and to external module packages that contain assembly; a user program's own package named `runtime` is exempt, because the check requires `in_std` or a dependency directory match. The `vendor/` prefix is stripped before lookup, so vendored copies of `golang.org/x/...` match their overlay directories.
3. `Loader::list` merges the file listings of the original directory and `overlay/<import path>`: overlay files are inserted into the same name-keyed map after the originals, so an overlay file shadows an original of the same name and otherwise simply adds a file.
4. The rule filters the merged list: `only` keeps just the listed originals (overlay files are always kept); `noarch` clears the `amd64` build tag so files are selected as for an unknown architecture, which picks the generic Go variants instead of assembly-backed ones; `cgo` permits files that import `"C"` in a standard-library package; `string x f` synthesizes a file declaring constant `x` with the contents of distribution file `f`, replacing a file `cmd/dist` would generate (used for `time/tzdata`, whose `zipdata` constant comes from `lib/time/zoneinfo.zip`).
5. Each surviving file is parsed. Overlay files go through `crates/load/src/overlay.rs:Declared::add`, which records every name they declare (methods keyed by receiver type, `init` and `_` excluded) and strips out body-less declarations named `original_F`, remembering `F` as a replaced-but-kept function. Original files are collected separately.
6. `Part::files` in `crates/load/src/lib.rs` then calls `Declared::remove_from` on each original file: declarations whose names the overlay also declares are deleted, and a kept original `F` is renamed to `original_F` so the overlay's replacement can still call it. Overlay files are placed first, originals after, and the merged list becomes the package. The same three-way split (package, own tests, external tests) is applied independently per part, so test files get their own overlay treatment.
7. From here the package is ordinary. Body-less declarations and `//go:linkname` references that the overlay (or the original library) leaves behind are resolved later against Go definitions in the whole program, compiler intrinsics in `crates/emit`, and the `rt_*` functions of `crates/rt` (`crates/lower/src/link.rs`); see [11 Runtime (dyigo-rt)](11-Runtime-dyigo-rt.md).

## Shared data types

The subsystem's vocabulary is two types in `crates/load/src/overlay.rs`: the parsed MANIFEST rules, and the set of names an overlay declares.

`crates/load/src/overlay.rs:Rule`

```rust
#[derive(Clone, Default)]
pub struct Rule {
    pub noarch: bool,
    pub cgo: bool,
    /// The name of a constant and the file with its value.
    pub string: Option<(String, String)>,
    pub only: Option<Vec<String>>,
}
```

One `Rule` per MANIFEST line. `noarch` selects files as for an unknown architecture; `cgo` permits files importing `"C"`; `string` is the (constant name, distribution file) pair for a generated-file replacement; `only` is the whitelist of original file names to keep — once `only` appears on a line, every following word is a file name, so it must come last. Test files are kept under `only` unless some test files are listed explicitly, in which case only the listed ones survive (whatever their build tags).

`crates/load/src/overlay.rs:Rules`

```rust
#[derive(Default)]
pub struct Rules(HashMap<String, Rule>);
```

The whole MANIFEST, keyed by import path. A key may end in `/...` to cover all packages below it (the MANIFEST uses this for `cmd/cgo/internal/...`); `Rules::get` tries the exact path first, then ancestor `/...` keys from longest to shortest, and falls back to the default (empty) rule. Comments start with `#`; an unknown rule word or a line without a colon is a load error naming the MANIFEST.

`crates/load/src/overlay.rs:Declared`

```rust
/// Names declared by overlay files; methods with their receiver type.
#[derive(Default)]
pub struct Declared {
    names: HashSet<String>,
    /// Those of functions that are replaced but stay under another name.
    kept: HashSet<String>,
}
```

`names` holds every top-level name the overlay files of one package part declare — plain names for functions, constants, variables and types, and `Receiver.Method` for methods (receiver reduced through pointers, parentheses and generic instantiation by the `base_name` helper). `kept` holds the subset named via a body-less `original_F` declaration: those originals are renamed rather than deleted. `init` and `_` are never recorded, so overlay and original `init` functions coexist.

## Key design decisions

- **Declaration-level replacement, not file copies.** Because an overlay declaration deletes the same-named original declaration, adaptations stay small and track the oracle across Go versions; whole-file shadowing exists but is the exception. The `original_F` convention lets a replacement wrap the original instead of reimplementing it.
- **The distribution is read-only.** All divergence lives in `overlay/` plus the MANIFEST; `reference/go` is never edited, so updating the Go version is a submodule bump plus fixing whatever the overlay no longer matches.
- **No Plan 9 assembler.** Packages whose assembly has no build-tag escape hatch get `noarch` treatment or overlay-supplied generic variants (`math`, `hash/crc32`, `internal/bytealg`, `internal/runtime/gc/scan` in the MANIFEST); `purego` and `math_big_pure_go` tags select Go fallbacks for `crypto/*` and `math/big`. Performance-critical pieces can later get Rust or LLVM implementations one at a time (`design/06-stdlib.md`).
- **`runtime` is split, not replaced.** The MANIFEST `only` whitelist keeps the allocator, collector and other scheduler-independent originals (about 150 files including tests); the rest of package `runtime` is overlay Go code calling into `rt`. See [12.1 Overlay Runtime Package](12-Standard-Library-Overlay-Go-Side/12.1-Overlay-Runtime-Package.md).
- **Missing implementations are build errors, not stubs.** Body-less functions resolve against the whole program, intrinsics, and `rt_*`; anything reachable and unresolved fails the build by name, which is what makes the overlay's contract with [11 Runtime (dyigo-rt)](11-Runtime-dyigo-rt.md) checkable without a maintained list.
- **The overlay also covers non-std packages with assembly.** The same mechanism applies to module packages (and the vendored `golang.org/x/sys/...` copies inside the distribution), not only to the standard library.

Sources:
- `crates/load/src/overlay.rs`
- `crates/load/src/lib.rs`
- `design/06-stdlib.md`
- `overlay/MANIFEST`

<sub>Generated by deepwiki-with-muse from `dyigo-wiki` @ `aedea4d37`</sub>
