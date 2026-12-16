# 02 Assembling `.s` files

## Choice: gc's assembler, then conversion of its objects

`go tool asm` of go1.27.4 is in the oracle toolchain that `tools/build-oracle.sh` builds (`target/oracle/pkg/tool/linux_amd64/asm`,
with `target/oracle/pkg/include/{textflag.h,funcdata.h,asm_amd64.h}`); dyigo already depends on that toolchain's `cgo` for programs
with `import "C"`. The assembler reads Plan 9 syntax with the C preprocessor (`#include`, `#define`, macros), encodes every amd64
instruction Go knows, including AVX-512 with masks and broadcasts, `BYTE`/`LONG` sequences and `PCALIGN`, and inserts the stack check
prologue and frame pointer handling. Its output is a Go object file, which dyigo's linker (lld) cannot read; a converter writes the same
code and data as an ELF relocatable object.

### Alternatives considered

| Approach | Why not |
|---|---|
| Translate Plan 9 syntax to AT&T or Intel syntax and let LLVM's assembler encode it | Go's mnemonics differ from both (`MOVOU`, `PSHUFL`, `VPBROADCASTQ` forms, operand order of `CMP`, AVX-512 suffixes `.Z`, `.BCST`, `.SAE`), and the survey (01) finds 98,000 AVX-512 operands and 3,400 raw encodings; the translator would be a second assembler, written and tested against gc's |
| Disassemble gc's objects and reassemble | Needs the object reader anyway, and loses nothing only if the disassembler is perfect |
| Use gccgo's way: no assembly, only alternatives | Already done with `purego`/`noasm`; it does not help the ~20 modules without alternatives |
| Link with gc's linker | dyigo's objects are ELF from LLVM; mixing linkers is not possible |

## Invocation

As cmd/go does for a package with `.s` files (`cmd/go/internal/work/gc.go`, `asmArgs`):

    asm -p <import path> -trimpath <dir> -I <dir with go_asm.h> -I <GOROOT>/pkg/include \
        -D GOOS_linux -D GOARCH_amd64 -D GOAMD64_v3 -gensymabis -o symabis <all .s files>
    asm -p <import path> ... -o <file>.o <file>.s            (for each file)

The order is cmd/go's: symbol ABIs first, with an empty `go_asm.h` in the `-I` directory (cmd/go/internal/work/gc.go); then the Go
code, which yields the real `go_asm.h` (04); then the assembly. Package `main` uses `-p main`; standard packages (tests of 05) need
`-std`.

`GOAMD64_vN` follows dyigo's target level (`zen3` and `native` count as v3 or v4 by their features). No `-shared` or `-dynlink`. (`<ABIInternal>` is already rejected by the assembler outside the
runtime.) The symbol ABI file lists the definitions (`def pkg.f ABI0`) and references (`ref pkg.g ABI0`), which 04 uses
before code is generated.

## The converter

A Rust crate (`crates/goobj`) that reads Go object files of the format of go1.27.4 (magic `\x00go120ld`, `cmd/internal/goobj`),
and writes ELF64 relocatable objects (with the `object` crate's writer, or a small writer of its own: one section per symbol, a symbol
table, `.rela` sections). It reads:

- defined symbols: text (with their size and the `FuncInfo` auxiliary symbol, for the argument size, which may be
  `ArgsSizeUnknown` = 0x80000000 for `TEXT ·f(SB), $n` without `-argsize`), data, read-only data, BSS, with their alignment
  (`Sym.Align`, set by `PCALIGN`); flags `DUPOK`, `NOPTR`, `RODATA`; local symbols (written `·x<>` in the source, stored without `<>`
  and with the ABI `static`, 0xFFFF);
- relocations: type, offset, size, addend, target;
- referenced symbols, in the object's index spaces (`PkgIdxSelf`, `PkgIdxNone`, hashed, builtin, by package; cmd/internal/obj/sym.go),
  by name and ABI. Names carry the package path escaped by `objabi.PathToPrefix` (`example.com/x%2ev2.f`): the converter and the reader
  of symbol ABI files unescape them.

It ignores `FUNCDATA`/`PCDATA`, pc tables and the references they add (`pkg.f.args_stackmap`, which only gc's compiler defines;
dyigo scans stacks conservatively), and DWARF. For names in tracebacks it writes a small DWARF unit (04).

### Symbol names

| In the Go object | In the ELF object | Why |
|---|---|---|
| Text `pkg.f`, ABI0 | `pkg.f.abi0` | The Go declaration `pkg.f` becomes dyigo's wrapper with dyigo's calling convention (03). dyigo's own choice: gc's linker adds `.abi0` only when an ABIInternal symbol of the same name exists |
| Local symbol `pkg.tbl` (ABI `static`) | `pkg.tbl.<hash of the file>`, local binding | File-private, as in gc |
| Data `pkg.x` defined by `GLOBL` | `var.pkg.x` | dyigo's name for package variables; a Go declaration of `x` is then external (04) |
| Reference to a Go function `pkg.g`, ABI0 | `pkg.g.abi0` | An ABI0 entry point that dyigo generates (03) |
| Reference to a Go variable `pkg.v` | `var.pkg.v` | Told apart from functions by the type checker (symbol ABI files list both as `ref`) |
| Reference to a runtime symbol (`runtime.memmove`, `runtime.morestack_noctxt`, `runtime.morestack`) | the runtime's ABI0 entry (03) | A fixed list; others are an error that names them |

### Relocations (amd64)

| Go | ELF | Note |
|---|---|---|
| `R_CALL`, `R_PCREL` (4 bytes) | `R_X86_64_PLT32` / `R_X86_64_PC32` | Go computes `S + A - (P + size)`, ELF `S + A - P`: the addend is Go's minus 4 (Go has already adjusted for immediates after the displacement) |
| `R_ADDR` (8 or 4 bytes) | `R_X86_64_64` / `R_X86_64_32` | As gc's linker writes them (cmd/link/internal/amd64/asm.go) |
| `R_TLS_LE` (4 bytes), without symbol | `R_X86_64_TPOFF32` against `rt_tls_g`, Go's addend unchanged (0), not PC-relative | gc's linker puts its `Tlsg` there; dyigo links executables that are not position-independent and `rt_tls_g` is in the executable's `.tbss` |
| `R_CALLIND` (size 0) | nothing | A marker of indirect calls (`CALL AX`) |
| `R_GOTPCREL`, `R_ADDROFF`, anything else | error | Only with `-dynlink`/`-shared`, which are not used |

### Sections and alignment

One section per symbol, so that the linker can drop unused ones. Text is aligned to 32 bytes, or more when `PCALIGN` asks
(`Sym.Align`); data to the largest power of two not above its size, at most 32, as gc's linker does (cmd/link/internal/ld/data.go),
so that `MOVOA`/`VMOVDQA` loads from `DATA` tables work. `DUPOK` symbols become COMDAT groups (or weak definitions); `RODATA` goes to
`.rodata`, the rest to `.data` or `.bss`.

The converter is checked against the oracle: `go tool nm` and `go tool objdump` of the same object, and the bytes of each text symbol
compared with those in the ELF output.
