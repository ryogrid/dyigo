# Standard Library Overlay

<details>
<summary>Relevant source files</summary>

- [`crates/load/src/overlay.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/load/src/overlay.rs)
- [`overlay/MANIFEST`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/overlay/MANIFEST)
- [`crates/load/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/load/src/lib.rs)
- [`crates/load/src/tags.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/load/src/tags.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)
- [`crates/driver/src/goasm.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/goasm.rs)

</details>

dyigo compiles the unmodified Go standard library from a GOROOT (`crates/driver/src/main.rs:goroot`, default `reference/go`, override `DYIGO_GOROOT`). Some of those sources cannot be compiled as they are: they call functions implemented in Plan 9 assembly, depend on gc's scheduler and allocator, or are files that `cmd/dist` generates at build time. The **overlay** is a directory tree (`overlay/` at the repository root, override `DYIGO_OVERLAY`, see `crates/driver/src/main.rs:overlay`) laid out by import path. Its Go files are merged into the original packages **file by file and declaration by declaration**, so no upstream file is copied whole. `overlay/MANIFEST` adds per-package rules that change which original files are read and with which build tags.

Control enters the subsystem once, when the driver builds its `Loader` (`crates/driver/src/main.rs:loader` calls `Loader::set_overlay`, which parses `MANIFEST` into `overlay::Rules`). From then on the package loader (`crates/load/src/lib.rs:Loader::parse_package` and `Loader::list`) consults the rules and the overlay directory for every standard-library package and for every external module package whose import path also exists under `overlay/` (for example `golang.org/x/sys/cpu`). What leaves the subsystem is an ordinary `Package` whose parsed `File`s already have the overlay applied. The type checker, lowering and code generation never know an overlay exists.

## Components

- [14.1 Overlay Mechanism and MANIFEST](14-Standard-Library-Overlay/14.1-Overlay-Mechanism-and-MANIFEST.md): the merge algorithm in `crates/load/src/overlay.rs` (`Rules`, `Rule`, `Declared`), where `crates/load/src/lib.rs` calls it, the `original_F` convention, and the MANIFEST rule syntax (`noarch`, `cgo`, `asm`, `only`, `string`).
- [14.2 Assembly Replacements in Crypto and Hashing](14-Standard-Library-Overlay/14.2-Assembly-Replacements-in-Crypto-and-Hashing.md): overlay files in `crypto/...`, `hash/crc32`, `internal/bytealg`, `internal/chacha8rand`, `internal/runtime/maps` and `math/bits` that call Rust functions in `crates/rt` instead of assembly, with run-time CPU-feature probes.
- [14.3 CPU Detection, ABI and System Call Shims](14-Standard-Library-Overlay/14.3-CPU-Detection-ABI-and-System-Call-Shims.md): bodies for the bodyless declarations of `internal/cpu`, `golang.org/x/sys/cpu`, `internal/abi`, `syscall` and `golang.org/x/sys/unix`.
- [14.4 Testing Package Support](14-Standard-Library-Overlay/14.4-Testing-Package-Support.md): the slim `testing/internal/testdeps` that the generated test `main` (from `crates/load/src/test.rs`) hands to `testing.MainStart`.

The largest overlay package, `overlay/runtime`, replaces the parts of `runtime` that depend on gc's scheduler and function tables. It works together with the Rust runtime and is covered in [13 Runtime (crates/rt)](13-Runtime-crates-rt.md).

## Subsystem diagram

```mermaid
flowchart TD
    DRV["crates/driver/src/main.rs: loader()"] -->|"set_overlay(overlay dir)"| SET["lib.rs: Loader::set_overlay"]
    MAN["overlay/MANIFEST"] --> READ["overlay.rs: Rules::read"]
    SET --> READ
    READ --> RULES["Loader.rules: Rules"]
    PP["lib.rs: Loader::parse_package"] -->|"rules.get(path)"| RULES
    PP -->|"tags: cgo, amd64 off for noarch"| TAGS["tags.rs: Tags"]
    PP --> LIST["lib.rs: Loader::list"]
    GOROOT["GOROOT src/p"] --> LIST
    OVDIR["overlay/p/*.go"] --> LIST
    LIST -->|"files by name, overlay wins"| PP
    PP -->|"overlay file"| ADD["overlay.rs: Declared::add"]
    PP -->|"original file"| PART["lib.rs: Part"]
    ADD --> PART
    PART -->|"Part::files"| REM["overlay.rs: Declared::remove_from"]
    REM --> PKG["Package.files"]
    PKG --> TC["Type checker and later stages"]
```

## Data flow

1. **Rules are read once.** `crates/driver/src/main.rs:loader` calls `Loader::set_overlay(&overlay())`. `crates/load/src/lib.rs:Loader::set_overlay` reads `dir/MANIFEST` with `crates/load/src/overlay.rs:Rules::read` and remembers the directory. `Rules::read` strips `#` comments, splits each line at the first `:` into a package path and words, and rejects unknown words.
2. **Packages are found in the overlay too.** `Loader::std_dir_exists` accepts a standard-library path if it is a directory in either `GOROOT/src` or the overlay, so the overlay could also add whole packages.
3. **Rule lookup.** `Loader::parse_package` (the `Source::Dir` branch) takes the rule for a standard-library package, or for a package of a required module, with `Rules::get`. That looks for an exact entry first, then the longest `prefix/...` entry. `rule.cgo` turns on the `cgo` tag (MANIFEST sets it for `net` and `os/user`, so they use libc's resolver and user lookups as with gc). `rule.noarch` turns off `amd64`. External packages that the overlay does not adapt lose `purego`/`noasm` so that their assembly is used. A standard-library package whose rule says `asm` gets `Package::std_asm` set and loses `purego`/`noasm` the same way (both unless `DYIGO_PUREGO` is set). MANIFEST uses this for `crypto/internal/fips140/nistec` (P-256).
4. **Directory listing.** `Loader::list` reads the original directory into a `BTreeMap` keyed by file name, then reads `overlay/<rel>` into the same map. An overlay file therefore replaces the original of the same name. A `vendor/` prefix is stripped so that vendored `golang.org/x/...` copies match the overlay too.
5. **File filtering.** For each file, `only` drops originals not listed (overlay files, recognised by `path.starts_with(overlay)`, are always kept). It also keeps listed `_test.go` files regardless of build tags. `string x f` drops the generated `zx.go`.
6. **Declaration merge.** Overlay files go through `Declared::add` and into `Part.ours`. Originals go into `Part.originals`. `Part::files` then calls `Declared::remove_from` on every original. That drops each declaration whose name an overlay file declares, and renames a function kept through a bodyless `original_F` stub to `original_F`.
7. **Generated constants.** For a `string` rule, `parse_package` synthesizes `z<name>.go` with `const <name> = ""` and fills it with the bytes of the GOROOT file using `test::set_string`. MANIFEST uses this for `time/tzdata`, reading `lib/time/zoneinfo.zip`.
8. The merged files are added with `Loader::add_file`. From here on the package is indistinguishable from an unmodified one.

## Shared data types

```rust
// crates/load/src/overlay.rs:Rule
#[derive(Clone, Default)]
pub struct Rule {
    pub noarch: bool,
    pub cgo: bool,
    /// A package of the standard library whose assembly is assembled (design/goasm), without the tag purego.
    pub asm: bool,
    /// The name of a constant and the file with its value.
    pub string: Option<(String, String)>,
    pub only: Option<Vec<String>>,
}

#[derive(Default)]
pub struct Rules(HashMap<String, Rule>);
```

`Rules` maps a MANIFEST package path (possibly ending in `/...`) to its `Rule`. A package without a rule gets `Rule::default()`: no flags, nothing filtered. `noarch` selects files as for an unknown architecture. `cgo` lets a standard-library package import `"C"` and keep foreign-language files. `asm` makes a standard-library package use its own assembly, which the driver assembles in `crates/driver/src/goasm.rs` (for packages with `std_asm`). `string` holds the constant name and the distribution-relative file. `only`, once it appears on a line, swallows every following word as a file name. So it must be the last word of a rule.

```rust
// crates/load/src/overlay.rs:Declared
/// Names declared by overlay files; methods with their receiver type.
#[derive(Default)]
pub struct Declared {
    names: HashSet<String>,
    /// Those of functions that are replaced but stay under another name.
    kept: HashSet<String>,
}
```

`names` holds every top-level name declared by the overlay files of one part of a package. Methods are recorded as `Recv.Method`, and `init` and `_` are excluded so that both sides keep theirs. `kept` holds the names of functions declared in the overlay as bodyless `original_F`. `Declared::add` deletes those stubs from the overlay file, and `Declared::remove_from` renames the original `F` to `original_F` instead of dropping it.

```rust
// crates/load/src/lib.rs:Part
/// Some of the files of a package, with their sources.
#[derive(Default)]
struct Part {
    over: overlay::Declared,
    ours: Vec<(PathBuf, File, Vec<u8>)>,
    originals: Vec<(PathBuf, File, Vec<u8>)>,
}
```

`parse_package` keeps three `Part`s: the package itself, its in-package tests, and its external `_test` package. Replacement is scoped to one part, so a test file in the overlay replaces declarations only among test files of the same kind.

## Key design decisions

- **Replace declarations, not files.** Because `Declared::remove_from` works on parsed `Decl`s, an overlay file only has to contain the functions that differ. Upstream code around them is compiled unchanged.
- **`original_F` for wrapping.** A bodyless `func original_F(...)` in an overlay file lets the new `F` call the upstream implementation (for example `original_GC` in `overlay/runtime/gc_dyigo.go`).
- **No assembler for the standard library.** `crates/load/src/tags.rs:Tags::default` includes `purego` and `noasm`, and the driver adds `purego` and `math_big_pure_go`. Packages under the overlay keep these portable variants. The overlay supplies Go or Rust-backed bodies where upstream has only assembly. The exception is a standard-library package with the MANIFEST `asm` rule (currently `crypto/internal/fips140/nistec`), whose assembly is used as with gc.
- **`runtime` is mostly selected, not overlaid.** The MANIFEST `runtime: only ...` rule keeps the allocator, GC, maps, channels and similar portable files and a listed set of tests. The rest comes from `overlay/runtime` and `crates/rt`.
- **Only standard library and adapted modules.** A program's own package named `runtime` is not affected, because rules apply only when `p.in_std` or the package comes from a required module.

Sources:

- `crates/load/src/overlay.rs`
- `overlay/MANIFEST`
- `crates/load/src/lib.rs`
- `crates/load/src/tags.rs`
- `crates/driver/src/main.rs`
- `crates/driver/src/goasm.rs`

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
