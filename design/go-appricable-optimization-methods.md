# Target-Independent & Middle-End Optimizations Applicable to Go

## Purpose and Scope

This document provides a comprehensive list of compiler optimizations performed prior to target-specific instruction selection, register allocation, and instruction scheduling, filtered specifically for **Go**. 

While the original catalog covers C++, optimizations relying on C++-specific semantics (such as inheritance/vtables, deterministic RAII destructors, C++ exceptions, `constexpr`/`consteval`, `volatile`, manual memory placement, or C++-style undefined behavior assumptions like strict aliasing and signed overflow) have been removed. The remaining optimizations apply to Go's frontend/SSA middle-end (e.g., `cmd/compile` or `gccgo`/`gollvm`).

The scope covers two layers:
1. **Go Frontend / High-Level IR Stage**: Transformations utilizing Go's type system, interfaces, generics (type parameters), closures, escape analysis, and built-in runtime semantics.
2. **Language-Independent Middle-End Stage**: Optimizations applied to SSA IR (such as Go's SSA backend or LLVM IR in `gollvm`).

*Note:* "Target-independent" is not strictly binary. Loop vectorization, loop transformations, inlining, and code size heuristics often consult target cost models or SIMD capabilities. These are annotated as **target-aware** where applicable.

---

## 1. Go Frontend & High-Level Semantic Optimizations

- **Post-instantiation generics optimization**: Eliminating redundant operations using concrete type and constant information after generic type parameters are stenciled/instantiated.
- **Generic function specialization**: Selecting or generating specialized implementations for specific type arguments (including dictionary-based vs. stenciled specialization).
- **Inter-instance generic optimization**: Performing constant propagation, dead branch elimination, and inlining per instantiated generic function.
- **Compile-time constant evaluation**: Evaluating constant expressions and built-in constant functions (`len`, `cap`, `unsafe.Sizeof`, etc.) at compile time.
- **Type-based specialization**: Simplifying operations using type properties (size, pointer-free/no-scan status for GC, underlying types, etc.).
- **Compiler directives utilization**: Utilizing directives such as `//go:noinline`, `//go:nosplit`, etc., to guide optimization and code generation.
- **Standard library / built-in idiom recognition**: Lowering known operations (`copy`, `clear`, `make`, `append`, `math/bits` functions, `memmove`/`memclr` patterns) into specialized IR intrinsics.
- **Closure simplification**: Materializing captured variables and closure structs, eliminating unused captures, and converting closure calls to direct calls when non-escaping.
- **Indirect call elimination (`func` values / interfaces)**: Devirtualizing or promoting indirect calls when the concrete target function or dynamic type can be statically proven.

## 2. Go Object Model, Values & Memory Allocation

- **Return value optimization / copy elision**: Avoiding unnecessary copies of struct/array return values by constructing directly into the caller's stack frame or registers (ABI-dependent).
- **Copy elimination / coalescing**: Removing redundant value copies without altering observable behavior.
- **Aggregate scalar replacement (SRA)**: Decomposing non-escaping structs and small arrays into individual SSA values per field/element.
- **Stack promotion (Escape Analysis)**: Allocating objects on the stack instead of the heap when escape analysis proves they do not outlive the stack frame.
- **Allocation elimination**: Completely eliminating heap or stack allocations when an object can be represented purely by scalar SSA values.
- **Partial object materialization**: Retaining only the fields of a struct that are actually accessed.
- **Dead field / unused member elimination**: Removing unused fields in internal/non-escaping structs where memory layout is not constrained by ABI or `unsafe` pointers.
- **Receiver pointer propagation and simplification**: Simplifying address calculations within methods when the receiver object or its fields are statically known.
- **Constant offset member access**: Resolving struct field accesses to constant offsets once layout is determined.
- **Zero-sized type (ZST) optimization**: Optimizing away storage and memory operations for `struct{}` and `[0]T` types.

## 3. Interfaces & Dynamic Type Information

- **Devirtualization**: Converting interface method calls into direct concrete function calls when the dynamic type is uniquely proven.
- **Local devirtualization**: Determining the concrete type of an interface value from local type assertions or assignments within a function.
- **Whole-program devirtualization**: Resolving interface targets across packages using whole-program visibility and type implementation analysis.
- **Speculative devirtualization**: Generating a fast path with a direct call guarded by a dynamic type check, falling back to interface dispatch.
- **Indirect-call promotion**: Promoting frequent interface or function-value call targets to direct calls (often guided by PGO).
- **Type assertion / type switch simplification**: Folding `x.(T)` or `switch x.(type)` to constants or direct branches when the dynamic type is statically known.
- **Unused type metadata / method table stripping**: Removing unreferenced reflection type descriptors and `itab` structures at link time.
- **Empty / no-op interface method simplification**: Eliminating calls when the resolved target method has no side effects.
- **Post-devirtualization inlining**: Applying standard inlining and constant propagation after an interface call is devirtualized.

## 4. Panic, Defer & Control Flow

- **Open-coded defers**: Inlining `defer` calls directly at function exit points instead of heap-allocating `_defer` records when control flow permits.
- **Defer cleanup coalescing**: Sharing common deferred cleanup paths across multiple `return` exits.
- **Panic / recover reachability analysis**: Removing unreachable panic paths or dead `recover` checks when a function is proven not to panic.
- **Tail call optimization**: Optimizing tail calls where no deferred functions or stack frame cleanup remain (limited in Go due to stack trace preservation, but applicable in specific internal/jump scenarios).
- **Tail recursion elimination**: Converting tail-recursive calls into loops when no `defer` or escaping stack references prevent it.

## 5. Basic Expression & Value Optimizations

- **Constant folding**
- **Constant propagation**
- **Sparse Conditional Constant Propagation (SCCP)**
- **Conditional constant propagation**
- **Copy propagation**
- **Forward propagation**
- **Backward propagation**
- **Value Range Propagation (VRP)** (crucial for bounds-check elimination in Go)
- **Bit-value propagation (known bits analysis)**
- **Sign, non-nil, alignment, and object size propagation**
- **Algebraic simplification**: e.g., `x + 0`, `x * 1`, `x ^ x`.
- **Comparison simplification**: Constant comparisons, self-comparisons, comparison inversion.
- **Boolean expression simplification**: Short-circuit preserving boolean simplifications.
- **Cast / conversion elimination**: Removing redundant type conversions that do not alter value representation.
- **Sign-extension / zero-extension / truncation simplification**
- **Bitmask and shift simplification**
- **Pointer and address expression simplification** (within Go's pointer arithmetic rules)
- **Operation canonicalization**
- **Commutative operand ordering normalization**
- **Expression tree flattening and restructuring**
- **Expression reassociation**
- **Common factor extraction / factoring**
- **Strength reduction**
- **Constant multiplication to shift/add conversion**
- **Constant divisor division and modulo optimization**
- **Integer bit-width narrowing**
- **Bitwise operation synthesis**
- **Idiom recognition**: `min`/`max`, `abs`, `clamp`, saturating arithmetic.
- **Bit manipulation idiom recognition**: `popcount`, bit scan (`clz`/`ctz`), bit rotation (`math/bits`).
- **Floating-point contraction**: Fused Multiply-Add (FMA) generation (target-aware; Go permits FMA unless explicitly prevented by `float64(x*y) + z`).
- **Complex number scalar lowering**: Decomposing `complex64`/`complex128` operations into real and imaginary floating-point scalar operations.
- **Compound operation / intrinsic lowering**
- **Unused expression result elimination**

## 6. Common Subexpression & Redundancy Elimination

- **Local Common Subexpression Elimination (Local CSE)**
- **Global Common Subexpression Elimination (Global CSE)**
- **Value Numbering**
- **Global Value Numbering (GVN)**
- **Sparse GVN**
- **Partial Redundancy Elimination (PRE)**
- **Full Redundancy Elimination (FRE)**
- **Redundant load elimination**
- **Redundant store elimination**
- **Store-to-load forwarding**
- **Memory Value Numbering**
- **Redundant address calculation elimination**
- **Redundant comparison / branch condition elimination**
- **Redundant type conversion / extension / truncation elimination**
- **Redundant nil-check elimination**
- **Redundant bounds-check elimination (BCE)**
- **Redundant pure function call elimination** (when side-effect-free status is proven)
- **Load partial redundancy elimination**
- **Memory dependence-based redundancy elimination**

## 7. Dead Code & Unreachable Code Elimination

- **Dead Code Elimination (DCE)**
- **Aggressive DCE (ADCE)**
- **Conditional dead code elimination**
- **Partial dead code elimination**
- **Dead Store Elimination (DSE)**
- **Global dead store elimination**
- **Dead assignment elimination**
- **Unused parameter / return value elimination** (for non-exported / internal functions)
- **Unused PHI / block argument elimination**
- **Unused function elimination**
- **Unused global variable / constant elimination**
- **Unused type metadata elimination**
- **Unreachable code / basic block / CFG edge elimination**
- **Side-effect-free expression and call elimination**
- **Redundant zero-initialization elimination** (removing redundant zeroing when immediately overwritten, respecting GC pointer safety)
- **Unused object / allocation elimination**
- **Reachability-based dead stripping** (linker dead-code elimination)

## 8. Control Flow Optimizations

- **CFG simplification**
- **Basic block merging**
- **Empty block removal**
- **Jump threading**
- **Conditional branch folding**
- **Branch inversion**
- **Branch condition propagation**
- **If-conversion** (predication / conditional moves)
- **Reverse if-conversion**
- **PHI optimization**
- **Tail merging / cross-jumping**
- **Code hoisting**
- **Code sinking**
- **Common branch condition merging**
- **`switch` statement simplification**
- **`switch` lowering to if-chains, jump tables, or binary search trees** (target-aware)
- **Loop exit condition simplification**
- **Loop exit merging**
- **Unreachable / panic terminator propagation**
- **Tail call / tail recursion optimization** (where stack/defer constraints allow)

## 9. Loop Optimizations

- **Loop canonicalization / normalization**
- **Loop simplification**
- **Preheader / latch / exit block construction**
- **Loop-Invariant Code Motion (LICM)**
- **Loop-invariant load hoisting**
- **In-loop CSE**
- **In-loop DCE**
- **Induction variable recognition**
- **Canonical induction variable creation**
- **Derived induction variable simplification and elimination**
- **Induction variable coalescing and substitution**
- **Induction variable strength reduction**
- **Loop trip count inference**
- **Linear function test replacement**
- **Loop peeling**
- **Loop unrolling (partial / full)**
- **Loop unswitching**
- **Loop rotation**
- **Loop interchange**
- **Loop fusion / jamming**
- **Loop fission / distribution**
- **Loop strip mining**
- **Loop tiling / blocking**
- **Loop skewing**
- **Loop reversal**
- **Loop coalescing / collapsing**
- **Loop splitting**
- **Loop versioning**
- **Runtime alias check loop versioning** (generating fast/slow loops when slice pointers do not overlap)
- **Loop predication**
- **Reduction recognition and reduction tree transformation**
- **Loop vectorization** (target-aware; supported in LLVM-based Go compilers and experimental Go SIMD)
- **SLP (Superword-Level Parallelism) vectorization**
- **If-conversion for vectorization**
- **Loop distribution / interchange for vectorization**
- **Unroll-and-jam**
- **Loop rerolling**
- **Software pipelining** (target-aware / backend-oriented)
- **Loop-carried dependence-based transformations**
- **In-loop address calculation hoisting / strength reduction**
- **In-loop bounds-check and nil-check elimination** (e.g., hoisting slice bounds checks out of loops)
- **In-loop allocation hoisting / sinking**

## 10. Memory, Pointer & Alias Optimizations

- **Alias analysis** (conservative points-to and slice/struct field disambiguation; *excludes* C++ strict TBAA due to `unsafe.Pointer` rules)
- **Points-to analysis**
- **Base-and-offset analysis**
- **Memory dependence analysis**
- **Escape analysis**
- **Stack allocation promotion**
- **Allocation elimination**
- **Scalar Replacement of Aggregates (SRA)**
- **mem2reg / memory-to-SSA promotion**
- **Load/store motion**
- **Load hoisting**
- **Store sinking / motion**
- **Store hoisting**
- **Dead store elimination**
- **Store-to-load forwarding**
- **`copy` / `clear` / `memmove` / `memclr` idiom recognition, expansion, and coalescing**
- **Memory copy elimination and coalescing**
- **Adjacent memory access coalescing** (combining narrow loads/stores into wider ones)
- **Memory access splitting**
- **Alignment inference and propagation**
- **Alignment-guided memory access transformation**
- **Dereferenceable range and slice/object size inference**
- **Bounds-check elimination**
- **Nil-check elimination**
- **Sub-object / struct field access simplification**
- **Stack slot coalescing** (sharing stack slots for non-overlapping live ranges, respecting GC stack maps)
- **Atomic operation simplification** (within Go's `sync/atomic` sequentially consistent memory model)
- **Memory operation reordering** (preserving observable behavior, synchronization rules, and GC write barriers)

## 11. Interprocedural & Whole-Program Optimizations (IPO / LTO)

- **Function inlining**
- **Partial inlining** (e.g., mid-stack inlining of fast paths while outlining slow/panic paths)
- **Limited inlining of recursive functions**
- **Post-inlining constant propagation, DCE, and CSE**
- **Function specialization**
- **Function cloning**
- **Interprocedural constant argument propagation**
- **Interprocedural return value propagation**
- **Function attribute inference** (pure, readonly, nonnull, no-panic, etc.)
- **Side-effect / mod-ref analysis**
- **Dead argument elimination**
- **Scalar promotion of arguments**
- **By-pointer argument scalarization** (for non-escaping pointer parameters)
- **Scalar replacement of return values**
- **Wrapper function elimination**
- **Interprocedural CSE / redundancy elimination**
- **Interprocedural DCE**
- **Reachability-based dead function elimination**
- **Indirect call simplification**
- **Devirtualization**
- **Indirect-call promotion**
- **Whole-program devirtualization**
- **Package/symbol internalization**
- **Visibility-based function and symbol simplification**
- **Global variable localization / constant propagation**
- **Global variable read-only promotion**
- **Cross-package inlining, constant propagation, and DCE**
- **ThinLTO / Full LTO** (available via `gccgo`/`gollvm`, or unified SSA export data in standard `gc`)
- **Identical Code Folding (ICF)** (linker-level deduplication of identical functions/read-only data)
- **Interprocedural escape and stack usage propagation**

## 12. Profile-Guided Optimization (PGO)

- **Profile-guided inlining** (natively supported in Go via `default.pgo`)
- **Hot/cold function classification**
- **Hot/cold basic block classification**
- **Branch probability-based CFG transformations**
- **Profile-guided block placement** (backend/linker-oriented)
- **Frequency-based loop unrolling and peeling**
- **Frequency-based loop unswitching**
- **Indirect-call promotion** (devirtualizing hot interface/func calls via PGO)
- **Value profiling-based specialization**
- **Speculative devirtualization**
- **Guarded speculative optimization**
- **Hot path specialization**
- **Cold path outlining**
- **Profile-guided code size vs. speed trade-offs**
- **Context-sensitive profile propagation**
- **Sample-based PGO / AutoFDO** (Go's PGO directly consumes CPU pprof profiles)

## 13. Parallelism & SIMD Vectorization

- **Auto-vectorization (Loop vectorization)** (target-aware; primarily in LLVM-backed Go compilers)
- **SLP vectorization**
- **SIMD idiom recognition**
- **Vector predication**
- **Vector loop versioning**
- **Vector interleaving**
- **Vector reduction**
- **Loop distribution for vectorization**
- **Data dependence analysis for vectorization legality**

## 14. Go Concurrency, Atomics & Memory Model Constraints

These include analyses and rules that permit or constrain optimizations under the Go Memory Model:

- **Atomic operation optimization**: Optimizing around `sync/atomic` operations while strictly preserving sequential consistency (happens-before edges).
- **Synchronization barrier constraints**: Restricting code motion (load/store hoisting or sinking) across channel operations, mutex locks/unlocks, `sync.WaitGroup`, and atomic operations.
- **GC write barrier preservation**: Ensuring pointer stores maintain required garbage collector write barriers and cannot be reordered or eliminated illegally.
- **Goroutine stack preemption safe-points**: Preserving safe-points in loops/calls so the Go runtime can preempt goroutines and scan stacks for GC.
- **Data-race-free assumptions**: Optimizing non-synchronized memory accesses within a single goroutine under the assumption of data-race freedom, while avoiding introducing new data races (e.g., avoiding speculative stores to shared memory).

## 15. Code Size, Compile Time & Debuggability

- **Size-budgeted inlining throttling** (Go's AST/inline cost budget model)
- **Tail merging / cross-jumping**
- **Common cold code outlining**
- **Duplicate function / block merging**
- **Unrolling / peeling throttling**
- **Code duplication cost control**
- **Optimization pass iteration limits**
- **Compile-time budget pass selection** (Go prioritizes fast compilation speeds)
- **Debug information preservation** (maintaining DWARF and `pclntab` stack trace accuracy across inlining and optimizations)
- **Optimization level pipeline selection**

## 16. Boundary with Target-Dependent Stages

The following typically reside in the backend rather than the target-independent middle-end, though IR lowering may prepare for them:

- **Instruction selection**
- **Instruction pattern matching**
- **Physical register allocation**
- **Spill / reload insertion**
- **Register class and constraint satisfaction**
- **ISA-specific peephole optimizations**
- **Instruction scheduling**
- **ABI-based argument and return register assignment** (e.g., Go's register-based internal ABI)
- **Machine-level branch layout and instruction compression**
- **Cache-line / instruction alignment padding**

## 17. Supporting Analyses (Non-Transforming)

- **SSA construction and updating**
- **Control Flow Graph (CFG) construction**
- **Dominator tree construction**
- **Post-dominator analysis**
- **Loop analysis and natural loop detection**
- **Scalar Evolution (SCEV)**
- **Induction variable and trip count analysis**
- **Alias analysis**
- **Points-to analysis**
- **Memory dependence analysis**
- **Data dependence analysis**
- **Escape analysis**
- **Liveness analysis** (crucial for both register allocation and GC stack liveness bitmaps)
- **Call graph analysis**
- **Interface implementation / type hierarchy analysis**
- **Dynamic type propagation**
- **Mod/ref analysis**
- **Function attribute inference**
- **Value range analysis**
- **Known bits analysis**
- **Alignment analysis**
- **Object / slice size and dereferenceable analysis**
- **Branch probability and block frequency analysis**
- **Profile / value profiling analysis**
- **Cost models**
- **Target transform information** (for target-aware passes)

## 18. Key Notes on Classification & Go Specifics

- **Excluded C++ Concepts**:
  - **C++ Templates & Metaprogramming**: `constexpr`/`consteval`, `if constexpr`, SFINAE/concepts, user-defined literals (Go uses simpler generics and standard constant folding).
  - **C++ Object Lifecycle**: Copy/move constructors, `std::move`, RVO/NRVO guaranteed elision rules, destructors, RAII cleanup chains, placement `new`, and Empty Base Optimization (EBO) (Go uses garbage collection, value copies, and `defer`).
  - **Class Inheritance & RTTI**: Vtables, `dynamic_cast`, `typeid`, `final` classes (Go uses structural interfaces and `itab`s).
  - **Exceptions**: `try`/`catch`, `noexcept`, stack unwinding tables (Go uses multiple return values and `panic`/`recover`).
  - **C++ Undefined Behavior & Memory Model**: Type-Based Alias Analysis (TBAA), signed integer overflow UB, `volatile` semantics, relaxed/consume atomic memory orders, and `thread_local` storage (Go defines signed overflow as two's complement wrap-around, has no `volatile` or goroutine-local storage, and enforces sequentially consistent atomics).
  - **C++ Coroutines & OpenMP**: Stackless coroutine frame elision and OpenMP directives (Go uses runtime-scheduled stackful goroutines).
- **Repeated Passes**: Passes like constant propagation, CSE, DCE, and CFG cleanup run multiple times before and after inlining and loop transformations.
- **GC & Runtime Coupling**: Unlike C++, Go's middle-end optimizations must continuously preserve GC pointer liveness maps, write barriers, and stack-split/preemption checks.