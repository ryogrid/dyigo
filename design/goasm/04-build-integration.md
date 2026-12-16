# 04 Build integration

## Loader (crates/load)

- **Files.** Besides `.go` files, a package's `.s` files that match the build constraints (file name suffixes and `//go:build`
  lines, with dyigo's tags) are collected, for packages outside the standard library and outside the overlay. In packages with
  `import "C"`, all `.s` and `.S` files go to the C compiler, as with cmd/go (go/build); those stay with cgo.
- **Symbol ABIs.** For a package with `.s` files the driver runs `asm -gensymabis` before lowering (02) and keeps the definitions and
  references.
- **Bodies.** Lowering accepts a function without body if the symbol ABI file defines it (today it reports "function … is not
  implemented", crates/lower/src/lib.rs). A function declared in Go and not defined anywhere is still that error.

## `go_asm.h`

Files may `#include "go_asm.h"` (23 in the survey) for constants and layouts of their own package, which gc writes with `-asmhdr`
(`cmd/compile/internal/gc/export.go`, `dumpasmhdr`):

- `#define const_<Name> <value>` for each package-level constant that is an integer, a boolean or a string (gc skips floats and
  complex numbers, cmd/compile/internal/gc/export.go);
- `#define <Type>__size <size>` and `#define <Type>_<field> <offset>` for each struct type declared at package level, without blank
  fields and without nested names.

dyigo writes the same from its type checker's information, with the same names and spellings, before assembling. The file goes into a
directory that is passed with `-I` (02).

## Driver (crates/driver)

- Finds the assembler like `cgo`: `DYIGO_ASM`, else `<DYIGO_GOROOT or the oracle>/pkg/tool/linux_amd64/asm`, with
  `<…>/pkg/include`; a clear error if it is missing ("assembly in package p needs gc's assembler; run tools/build-oracle.sh or set
  DYIGO_ASM").
- Assembles each `.s` file and converts the object (02), in parallel with the compilation of modules.
- **Cache**: like LLVM objects (`object` in crates/driver/src/main.rs), keyed by the contents of the `.s` file, of `go_asm.h` and of
  the headers it includes, the flags, and the version of the assembler and of dyigo.
- The converted objects are linked with the others, with their DWARF units before the runtime's (names in tracebacks, 03).

## Emitter (crates/emit)

- For each assembly function with a Go declaration: the wrapper of 03, which replaces the "external" declaration that bodyless
  functions get today.
- For each reference from assembly to a Go function: the ABI0 entry of 03; the function is kept even if no Go code calls it.
- **Package variables used by assembly.** References (`ref pkg.v`) map to `var.pkg.v`. A variable that assembly references or defines
  is excluded from dyigo's folding of read-only globals and from their `available_externally` copies (design/o2/03), or a value written
  by assembly would be folded to its zero. A variable that assembly defines with `GLOBL`/`DATA` and Go declares (gc's linker lets `DATA`
  replace a Go variable without initialiser) is external in the package's module but keeps its registration as a root of the
  collector. A `GLOBL` without `NOPTR` and without Go declaration has no type: it is treated as holding no pointers, with a warning.

## Other commands

- `dyigo test` packages with `.s` files work the same way; a file named `x_test.s` is not a test file (only `_test.go` are) and
  belongs to the package.
- `dyigo emit-llvm` shows the wrappers; `dyigo build -x`-like tracing is out of scope.
- `go vet`'s `asmdecl` check is replaced by the size check of 03.
