# LLVM Backend

<details>
<summary>Relevant source files</summary>

- [`crates/llvm/Cargo.toml`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/llvm/Cargo.toml)
- [`crates/llvm/build.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/llvm/build.rs)
- [`crates/llvm/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/llvm/src/lib.rs)
- [`crates/llvm/src/late.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/llvm/src/late.rs)
- [`crates/llvm/src/keep.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/llvm/src/keep.rs)
- [`crates/llvm/examples/compile.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/llvm/examples/compile.rs)
- [`crates/rt/src/level.rs`](https://github.com/ryogrid/dyigo/blob/1bcf467c9ce80f5a49afee2dfee9712011f7a639/crates/rt/src/level.rs)
- [`crates/driver/src/main.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/driver/src/main.rs)
- [`crates/emit/src/lib.rs`](https://github.com/ryogrid/dyigo/blob/6b7e8bccae56b0e8a162f1d59193a0e1b18c9b08/crates/emit/src/lib.rs)

</details>

The `dyigo-llvm` crate (`crates/llvm`) is, in the words of its own header, "the only crate that talks to LLVM: textual IR in, object file out". It binds a small set of LLVM-C functions directly with `extern "C"` declarations (no `llvm-sys` or `inkwell` dependency — `crates/llvm/Cargo.toml` lists no dependencies at all) and links against the shared `libLLVM` 18 that `crates/llvm/build.rs` finds on the system. Its single public entry point, `crates/llvm/src/lib.rs:compile`, takes one module of LLVM IR text produced by the code generator ([11 Code Generation (emit)](11-Code-Generation-emit.md)), parses and verifies it, runs LLVM's new-pass-manager pipeline, applies dyigo's own post-optimisation passes, and writes an x86-64 ELF object file (or returns the optimised IR as text).

Control enters from the driver ([3 The dyigo Command (Driver)](3-The-dyigo-Command-Driver.md)): `dyigo build`/`run` compile each module in a child process via the hidden `dyigo llvm-compile` subcommand (`crates/driver/src/main.rs:compile_apart`), while `dyigo emit-llvm` calls `compile` in-process with `print = true` and no output file. The driver also uses the crate's `Target`, `OptLevel`, `ZEN3` and `has` to turn `-march=`, `GOAMD64` and `-O0` into code-generation settings. The resulting object files leave the subsystem for the link step together with the runtime ([13 Runtime (crates/rt)](13-Runtime-crates-rt.md)).

## Components

- [12.1 LLVM Interface and Target Levels](12-LLVM-Backend/12.1-LLVM-Interface-and-Target-Levels.md) — `build.rs` discovery of `libLLVM`, the FFI declarations, `Target`/`OptLevel` and the x86-64 level mapping (`v1`–`v4`, `ZEN3`, native), one-time LLVM initialisation, the `compile`/`compile_module` pipeline and the object-file section renaming.
- [12.2 Post-Optimization Passes: Late Changes and Keep-Alive](12-LLVM-Backend/12.2-Post-Optimization-Passes-Late-Changes-and-Keep-Alive.md) — the hand-written IR rewrites in `late.rs` (removing `@dyigo.whole` marks, splitting small frame copies, redirecting `bcmp` to `rt_bcmp`) and `keep.rs` (dropping write barriers on frame slots, keeping loop base pointers alive for the conservative garbage collector).

## Subsystem diagram

```mermaid
flowchart TD
    EMIT["crates/emit: Module (name, ir)"]
    DRV["crates/driver/src/main.rs"]
    APART["compile_apart: dyigo llvm-compile child"]
    EMITLLVM["dyigo emit-llvm (in-process)"]
    BUILD["crates/llvm/build.rs: locate libLLVM 18"]
    TGT["lib.rs: Target, OptLevel"]
    LEVEL["crates/rt/src/level.rs: has, ZEN3"]
    COMPILE["lib.rs: compile / compile_module"]
    LLVMLIB["libLLVM.so (LLVM-C API)"]
    LATE["late.rs: remove_marks, change"]
    KEEP["keep.rs: drop_frame_barriers, run"]
    REN["lib.rs: rename_sections"]
    OBJ["ELF object file (.o)"]

    EMIT --> DRV
    DRV --> TGT
    TGT --> LEVEL
    DRV --> APART
    DRV --> EMITLLVM
    APART --> COMPILE
    EMITLLVM --> COMPILE
    BUILD -. "link-lib" .-> LLVMLIB
    COMPILE --> LLVMLIB
    COMPILE --> LATE
    COMPILE --> KEEP
    COMPILE --> REN
    REN --> OBJ
```

`level.rs` physically lives in the runtime crate and is included into `dyigo-llvm` with `#[path = "../../rt/src/level.rs"] mod level;`, so the compiler and the runtime share one definition of the processor levels.

## Data flow

1. **Build time.** `crates/llvm/build.rs:main` searches `DYIGO_LLVM_LIB`, then `/usr/lib/llvm-18/lib`, `/usr/lib/x86_64-linux-gnu` and `/usr/lib64` for `libLLVM.so.18.1` or `libLLVM-18.so`, panics if none exists, and emits `cargo:rustc-link-lib=dylib:+verbatim=...` for the first hit. Only the shared library is needed, not LLVM's development headers.
2. **Choosing a target.** The driver's `Options::target` returns `Target::native(opt)` for `-march=native` and `Target::level(opt, level)` otherwise (`crates/driver/src/main.rs:target`). `Target::level` maps level `1` to CPU `x86-64`, `ZEN3` (35) to `x86-64-v3` plus `+aes,+pclmul,+vaes,+vpclmulqdq,+sha,+adx`, and `n` to `x86-64-v{n}`; it reads `DYIGO_LLVM_ARGS` and `DYIGO_PASSES`, and appends `-inline-threshold=600` and `-enable-loop-versioning-licm` unless the respective option was already given (`crates/llvm/src/lib.rs:Target::level`). Loop versioning on run-time aliasing checks lets loads and stores be hoisted out of loops; the source comment cites TPC-H on goopg running 2 to 4 % faster for 0.03 % more text.
3. **Crossing the process boundary.** `compile_apart` writes the module IR to a `.ll` file and runs `dyigo llvm-compile <name> <input> <out> <Target::to_args()>`. The child rebuilds the target with `Target::from_args` and calls `compile` (`crates/driver/src/main.rs:run`). If the child dies from a signal, `compile_apart` retries once with `-enable-implicit-null-checks=false`, working around an LLVM 18 crash in the implicit-null-check pass.
4. **Global initialisation.** `crates/llvm/src/lib.rs:init` runs once per process (`std::sync::Once`): it initialises the X86 target, MC layer, asm printer and parser, and passes `-spp-no-entry`, `-enable-implicit-null-checks` (or `=false`) plus `Target::args` to `LLVMParseCommandLineOptions`. Because LLVM options are process-global, the retry with different options needs a fresh process — the reason for step 3.
5. **Parse and verify.** `compile_module` creates a fresh `LLVMContext`, copies the IR into a memory buffer, drops the Rust string, parses with `LLVMParseIRInContext` and verifies with `LLVMVerifyModule`. Value names are discarded unless printing. Modules larger than `LARGE_MODULE` (6 MiB of text) get a `function-inline-threshold=225` attribute on every function.
6. **Optimise.** A target machine is created for `x86_64-unknown-linux-gnu` with static relocation and the default code model, then `LLVMRunPasses` runs `default<O3>` (or `default<O0>` for `OptLevel::None`, or `DYIGO_PASSES`) followed by `function(place-safepoints)`. With `DYIGO_PASS_LOG` set, `LLVMPassBuilderOptionsSetDebugLogging` makes LLVM print each pass of the pipeline as it runs.
7. **dyigo's late passes.** `late::remove_marks` always runs; at `OptLevel::Default` the module then goes through `keep::drop_frame_barriers`, `late::change` and finally `keep::run`, each skippable for debugging via `DYIGO_NO_LATE` (`all`, `frame`, `change`, `keep`). `DYIGO_VERIFY` re-verifies afterwards. Details: [12.2](12-LLVM-Backend/12.2-Post-Optimization-Passes-Late-Changes-and-Keep-Alive.md).
8. **Emit.** With `print`, the module is printed to a string; with an output path, `LLVMTargetMachineEmitToFile` writes an object file and `rename_sections` patches section names in place: `.note.GNU-split-stack` becomes `.note.xNU-split-stack` (so linkers do not rewrite stack checks in functions calling C) and `.llvm_faultmaps` becomes `go_faultmaps` (a name for which linkers define start/stop symbols).
9. **Cleanup.** `compile` calls `malloc_trim(0)` after modules over 1 MiB of IR so memory LLVM freed returns to the system.

```mermaid
sequenceDiagram
    participant D as "driver compile_apart"
    participant C as "dyigo llvm-compile"
    participant L as "dyigo_llvm compile"
    participant LL as "libLLVM"
    participant P as "late.rs / keep.rs"
    D->>C: "spawn with .ll path, out path, Target::to_args"
    C->>L: "compile(name, ir, Target::from_args, out, false)"
    L->>LL: "init: X86 target, LLVMParseCommandLineOptions"
    L->>LL: "LLVMParseIRInContext, LLVMVerifyModule"
    L->>LL: "LLVMRunPasses default O3 + place-safepoints"
    L->>P: "remove_marks, drop_frame_barriers, change, keep::run"
    L->>LL: "LLVMTargetMachineEmitToFile"
    L->>L: "rename_sections(out)"
    C-->>D: "exit status"
    D->>C: "on signal: respawn with -enable-implicit-null-checks=false"
```

## Shared data types

The input to the subsystem is the code generator's module, which carries nothing but a name and IR text:

```rust
// crates/emit/src/lib.rs:Module (line 192)
pub struct Module {
    pub name: String,
    pub ir: String,
}
```

`name` becomes the LLVM buffer/module name and appears in error messages; `ir` is the complete textual LLVM IR of one module.

Code-generation settings are described by two types in `crates/llvm/src/lib.rs`:

```rust
// crates/llvm/src/lib.rs:OptLevel (line 59)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptLevel {
    None,
    Default,
}
```

```rust
// crates/llvm/src/lib.rs:Target (line 72)
/// How to generate code.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Target {
    pub opt: OptLevel,
    /// Names of LLVM for the processor and its features.
    pub cpu: String,
    pub features: String,
    /// The pipeline of passes, and options of LLVM as for `opt`. For experiments, the variables
    /// DYIGO_PASSES and DYIGO_LLVM_ARGS set them.
    pub passes: Option<String>,
    pub args: Vec<String>,
}
```

- `opt` selects both the target-machine codegen level (0 or 2) and the default pipeline (`default<O0>` or `default<O3>`); dyigo's late passes other than `remove_marks` run only for `OptLevel::Default`.
- `cpu` / `features` go straight to `LLVMCreateTargetMachine`.
- `passes`, when `Some`, replaces the default pipeline string; `place-safepoints` is always appended.
- `args` are LLVM command-line options. They only take effect the first time `init` runs in a process.
- `Target::to_args` / `Target::from_args` serialise a `Target` as positional strings (`"0"`/`"2"`, cpu, features, passes or `"-"`, then the args) for the `llvm-compile` child; the two must stay in sync. Because the driver's object cache hashes `{:?}` of the `Target`, changing any field also invalidates cached objects (`crates/driver/src/main.rs:object`).

The processor levels are plain `u8` values shared with the runtime:

```rust
// crates/rt/src/level.rs:ZEN3 (line 4)
/// The levels of x86-64 (GOAMD64) have the numbers 1 to 4.
pub const ZEN3: u8 = 35;
```

`level::has(level)` checks with `is_x86_feature_detected!` whether the running machine supports a level; the driver uses it to resolve `-march=native` to the highest of 4, `ZEN3`, 3, 2 that the host has.

Internally, `Guard(NonNull<c_void>, unsafe extern "C" fn(Ref))` owns an LLVM object (context, module, target machine, pass-builder options) and calls its dispose function on drop; the child pages describe it in detail.

## Key design decisions

- **One FFI crate, text interface.** Everything upstream produces IR as text; only `dyigo-llvm` touches LLVM. The FFI surface is a hand-written `extern "C"` block per file (`lib.rs`, `late.rs`, `keep.rs`), all linked against one pinned LLVM version (`SUPPORTED = "18"` in `build.rs`).
- **One process per module in builds.** LLVM's command-line options are global and its implicit-null-check pass can crash; compiling in a child lets the driver retry a module with different options and survive crashes (`crates/driver/src/main.rs:compile_apart`). A fresh `LLVMContext` per module also keeps memory per module.
- **Static relocation, fixed triple.** Objects are always `x86_64-unknown-linux-gnu`, relocation model static, "like gc's default build mode" (comment in `compile_module`).
- **`ZEN3` is the default level.** With `GOAMD64` unset the driver picks `ZEN3` (`crates/driver/src/main.rs:default_level`), i.e. `x86-64-v3` plus the AES/CLMUL/SHA/ADX extensions the library's hash and crypto code uses.
- **Safepoints only in loops.** `-spp-no-entry` restricts `place-safepoints` to loop backedges, because generated functions already begin with a stack check.
- **Correctness passes after LLVM.** Conservative stack scanning can lose objects after strength reduction; `keep.rs` repairs this after LLVM's optimiser instead of constraining it (risk R1 in `design/00-overview.md`, see [12.2](12-LLVM-Backend/12.2-Post-Optimization-Passes-Late-Changes-and-Keep-Alive.md)).
- **Debug knobs via environment.** `DYIGO_LLVM_LIB`, `DYIGO_LLVM_ARGS`, `DYIGO_PASSES`, `DYIGO_PASS_LOG`, `DYIGO_NO_LATE` and `DYIGO_VERIFY` change behaviour without recompiling; `crates/llvm/examples/compile.rs` compiles a single `.ll` file the way dyigo does, for reproducing LLVM crashes, and with `PRINT` set prints the module after LLVM's passes and dyigo's own instead of just reporting `ok`.

Sources:
- crates/llvm/Cargo.toml
- crates/llvm/build.rs
- crates/llvm/src/lib.rs
- crates/llvm/src/late.rs
- crates/llvm/src/keep.rs
- crates/llvm/examples/compile.rs
- crates/rt/src/level.rs
- crates/driver/src/main.rs
- crates/emit/src/lib.rs

<sub>Generated by deepwiki-with-muse from `dyigo` @ `6b7e8bcca`</sub>
