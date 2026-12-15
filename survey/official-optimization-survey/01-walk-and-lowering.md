# gc front/middle end (walk, order, staticinit, ssagen lowering, alg): what dyigo has

Scope: decisions gc makes before SSA optimisation (walk/*, order.go, staticinit, ssagen lowering forms,
intrinsics, reflectdata/alg) and runtime fast paths that the compiler aims at. Generic folding, CSE and DCE are left out.
gc = `reference/go/src/cmd/compile/internal/...`; dyigo paths are under `crates/`.

How it was checked: code reading in both trees, plus two probe programs compiled with
`target/release/dyigo emit-llvm` (IR after O3); they were not kept. When an item says "probe", it is backed by that IR, and
the name is that of the function in the probe.

Legend for the dyigo column: **Done**, **Partial**, **Missing**, **LLVM** (LLVM's O3 or codegen does it given dyigo's IR).
Cost and benefit are rough: L, M or H.

## Summary of real gaps (ordered by benefit/cost)

| # | Gap | Cost | Benefit |
|---|---|---|---|
| 4 | `m[k] = append(m[k], …)` does two hash lookups (mapaccess1 + mapassign); gc does one mapassign | L | M |
| 37 | `x.f = append(x.f, v)` stores ptr/len/cap behind a write-barrier test on every append; gc stores only len unless it grew | L–M | L–M |
| 28/29 | Assertions to interfaces and type switches with interface cases: 1-entry cache per site, one per case; gc has one `typeAssert`/`interfaceSwitch` call with a multi-entry cache | L–M | M (polymorphic sites such as fmt) |
| 25 | A constant composite literal converted to an interface allocates (`any(P{1,2})` → mallocgc); gc points at read-only data | L | L–M |
| 33 | `==` on structs/arrays with more than 4 parts or with interface fields: both operands are copied to the stack, then `rt_eq` interprets the descriptor; gc calls a generated eq func on the addresses | L–M | L–M |
| 43 | `move2heap` (stack backing store for appended slices that escape only at the end) | H | M |
| 12, 15, 17, 18, 57b | Small items: `[]byte(a+b)`, `[]byte("const")` that is written to, `len([]rune(s))`, `len(string(b))`, `bits.RotateLeft*` with a variable count | L each | L each |

Static initialisation through inlined calls (56b, `var ErrX = errors.New("x")`) is rated with the interprocedural items, in
03 #33 (medium benefit).

Where dyigo goes further than gc: slice literals that are never modified *are* read-only data. The `f$buf` variants let callers
provide memory for results. Variable-size `make` goes on the stack up to 128 bytes (gc: 32). Parity, not beyond: `[]byte(s)` without a
copy when the result is not modified (gc ≥ 1.22 does it too, `Debug.ZeroCopy`), and `m[k] op= v` as one mapassign.

## Table

| # | Optimisation (gc place) | What it does | dyigo | LLVM would? | Feasibility / cost / benefit |
|---|---|---|---|---|---|
| **Maps** |||||
| 1 | Fast map variants (walk/walk.go `mapfast`, expr.go `walkIndexMap`) | `mapaccess{1,2}/assign/delete_fast32/64/64ptr/str` by key kind; values ≤128 B | **Done**: emit/stmt.rs `map_call` | – | – |
| 2 | Big values: `zeroVal` / `mapaccess1_fat` (walkIndexMap) | missing key yields the address of a zero buffer | **Done**: stmt.rs `MapGet` (≤ZERO_VAL → mapaccess1, else mapaccess2) | – | – |
| 3 | `m[k] op= v` (walk/assign.go `walkAssign`, OASOP) | one mapassign, operate through the pointer | **Done**: lower/stmt.rs `op_assign` → `Stmt::MapSlot` (div/mod read first, as gc) | – | – |
| 4 | `m[k] = append(m[k], …)` (assign.go `walkAssign` "mapAppend"; order.go `safeMapRHS`) | the mapassign pointer is reused for the append | **Missing**: probe `group` calls `mapaccess1_faststr` + `mapassign_faststr` | No: mapassign writes memory, so it cannot be merged with the read | L cost (lower/stmt.rs assignment: when `Lhs::Map` and the rhs is append of the same index, evaluate the elements first, then `MapSlot` → Append → store through the slot). M benefit (grouping idiom: halves the hashing) |
| 5 | `m[string(b)]` without a copy (order.go `mapKeyReplaceStrConv`) | temporary string over b's bytes, also inside struct keys | **Done**: escape/lib.rs `number`/`share` (MapGet, MapDelete, Aggregate keys) | – | – |
| 6 | `for k := range m { delete(m,k) }` → mapclear (range.go `isMapClear`) | idiom | **Done** (design/o2/08) | – | – |
| 7 | `makemap_small`; non-escaping map with ≤8 hint on the stack with one group (builtin.go `walkMakeMap`) | no heap map header and group | **Done**: stmt.rs `make_map` | – | – |
| 8 | Large map literals from static key/value arrays in a loop (complit.go `maplit`, >25 entries) | smaller code | **Missing**: lower/expr.rs emits one `MapSet` per entry (with a size hint) | No | L cost; benefit only code size/compile time |
| 9 | Map range (range.go → mapIterStart/Next) | iterator in the frame | **Done**, equivalent (`rtMapIterInit`, `mapIterNext`) | – | – |
| 10 | Swiss-table group SIMD intrinsics (ssagen/intrinsics.go, `internal/runtime/maps.ctrlGroupMatch*`, bitset ops) | SSE matching of control words | **Done**: emit/intrinsics.ll | – | – |
| **Strings and conversions** |||||
| 11 | `concatstring2..5`/`concatstrings` with a 32-B stack buffer for non-escaping results (expr.go `walkAddString`) | no heap for small temporary concatenations | **Done**: emit/expr.rs `Concat`, `buffer(e.mem, 32)` | – | – |
| 12 | `[]byte(a+b+…)` → `concatbyte2..5`/`concatbytes` (walkAddString with `conv`, convert.go `walkStringToBytes`) | one copy, one allocation | **Missing**: probe `catb` is `concatstring2` + `stringtoslicebyte` (two copies, two allocations) | No (runtime calls) | L cost (pattern in emit `conversion` or lowering; the runtime already has concatbyte*). L benefit |
| 13 | `string(b)` without a copy in `==`/`<`, concatenations with a literal, switch tags, map keys (order.go OBYTES2STRTMP) | no allocation | **Done**: escape/lib.rs `share`, lower/stmt.rs:641 (switch) | – | – |
| 14 | `[]byte(s)` without a copy when the result is not modified (order.go; escape.go `Debug.ZeroCopy`, gc ≥ 1.22) | no allocation | **Done (parity)**: escape `decide` → `Storage::Shared` whenever the result is not modified | – | – |
| 15 | `[]byte("const")` → exact `[n]byte` (stack if it does not escape) + inline copy (convert.go `walkStringToBytes`) | no runtime call | **Partial**: shared if unmodified; otherwise `runtime.stringtoslicebyte` (probe `bconst`) | No | L/L |
| 16 | Stack buffers for `slicebytetostring`, `stringtoslicebyte/rune`, `slicerunetostring`, `intstring` (convert.go) | no heap for small temporaries | **Done**: expr.rs `conversion` with `buffer` (runes: 128 B) | – | – |
| 17 | `len([]rune(s))` → `countrunes` (builtin.go `isRuneCount`) | no slice is made | **Missing**: probe `runes` calls `stringtoslicerune` (stack buffer, heap above 32 runes) | No (call) | L/L (match `Len(Convert)` in lowering; `countrunes` is in the runtime) |
| 18 | `len(string(b))` → `len(b)` (`isByteCount`) | no conversion | **Missing** (rare) | No | L/very L |
| 19 | Range over string: ASCII inline, `decoderune` otherwise (range.go `walkRange`) | fast path | **Done**: stmt.rs `DecodeRune` (+ `rt_decode_rune`) | – | – |
| 20 | `s == "lit"`: length first, then memequal or combined loads (compare.go `walkCompareString`) | cheap constant compares | **Done/LLVM**: expr.rs `compare` (length, then memcmp); O3 turns it into `bcmp` with constant size (probe `eqs`), and codegen's ExpandMemCmp makes loads of it | yes, the load part | – |
| 21 | String switches (switch.go `stringSearch`) | binary search | **Done**, by length then words (design/o2/06) | – | – |
| 22 | `unique.Make(string(b))` without a copy | – | **Done**: escape `number` | – | – |
| **Interfaces** |||||
| 23 | `convT16/32/64/string/slice`, `convTnoptr` choice (convert.go `dataWordFuncName`) | specialised boxing | **Done**: expr.rs `iface_data` (+ size-class malloc for others) | – | – |
| 24 | No allocation for zero-size, zero values (`zeroVal`), 1-byte values (`staticuint64s`), constants (convert.go `dataWord`) | static data | **Done**: `iface_data` (`rt_zerobase`, `@go.zero`, `rt_small_ints`, `@const.*`); escape `decide` substitutes known constants | – | – |
| 25 | Static composite literal → read-only data (`dataWord`, `isStaticCompositeLiteral`; order.go) | `any(T{1,2})` with no allocation | **Missing**: probe `lit` calls `mallocgcSmallNoScanSC2` for `P{1,2}`. `iface_data` only takes the path for `is_const()`, which excludes `Aggregate` | No | L cost (use `literal(…, wanted=true)` / `x.data()` in `iface_data`). L–M benefit (struct error values, fmt arguments) |
| 26 | Non-escaping boxing on the stack (`dataWord` Esc) | – | **Done**: `Storage::Stack/Caller` | – | – |
| 27 | `x.(T)` with concrete T from a non-empty interface: compare with the static itab (ssagen/ssa.go `dottype1`, `targetItab`) | a single pointer compare | **Partial**: `type_word` tests nil and loads `itab.type`, then compares (expr.rs `type_word`/`type_matches`) | No (LLVM cannot know itabs are unique) | Needs a unique itab per (I,T). dyigo registers static itabs with the runtime (rtype.rs `itab`, overlay `itabsinit`), but whether their linkage is unique across modules was not checked. L cost, L benefit (one dependent load) |
| 28 | Assertion/conversion to an interface: `typeAssert` with a per-site multi-entry cache (walk/expr.go `makeTypeAssertDescriptor`, runtime/iface.go) | cheap at polymorphic sites | **Partial**: one cached itab per site, `rtItab` → `getitab` on a miss, refreshed 1/64 of the time (expr.rs `find_itab`, overlay/runtime/type_dyigo.go `rtItab`) | No | Port gc's descriptor and the runtime `typeAssert` (already in the runtime). L–M cost; M benefit where sites see many types (fmt `handleMethods`) |
| 29 | Type switch with interface cases: one `interfaceSwitch` call with a cache that returns the case (switch.go `walkSwitchType`) | one lookup per switch | **Partial**: concrete cases use a hash jump table (design/o2/04), but each interface case is a separate cached `find_itab` (probe `sw`: three probes, three possible `rtItab` calls) | No | L–M cost (emit runtime `interfaceSwitch` with descriptor). M benefit for fmt-style switches |
| 30 | Interface vs concrete `==` without boxing (compare.go `walkCompare`) | type compare + value compare | **Done**: expr.rs `compare_mixed` | – | – |
| 31 | iface == iface: compare tab words, then `efaceeq/ifaceeq` (`walkCompareInterface`) | – | **Done**, equivalent (`rt_iface_eq`, opaque Rust). Possible beyond gc: inline the direct-type case (pointer compare) for `err == io.EOF` | No (rt is not visible to LLVM) | L/L |
| 32 | Concrete type switch by type-hash jump table (switch.go `tryJumpTable`) | – | **Done** (stmt.rs `type_switch`) | – | – |
| **Comparison and hashing (reflectdata/alg.go)** |||||
| 33 | `==` on structs/arrays: inline ≤4 parts, else a generated eq func called with the addresses (compare.go `walkCompare`, alg.go `geneq`) | cheap fields first, then strings by length, then memequal | **Partial**: inline ≤4 parts without interfaces (expr.rs `equal_parts` MAX=4). Otherwise `rt_eq` walks the descriptor at run time. The probe `eq5` (5 strings) memcpys both 80-B operands to allocas before `rt_eq` | No | L–M cost (generate `@type.eq.*` for any size, loops for arrays; compare places by address). L–M benefit |
| 34 | Per-type hash functions (alg.go `genhash`, memhash32/64…) | – | **Done** for map keys: emit/calls.rs `hash_func`, `equal_func` | – | – |
| 35 | memequal0/8/…/128 as `Equal` of the type | – | **Done** via `@type.eq.*` (rtype.rs) | – | – |
| **Slices** |||||
| 36 | append: inline capacity test, `growslice` only on growth (ssagen/ssa.go `append`) | – | **Done**: stmt.rs `append` | – | – |
| 37 | **In-place append** `s = append(s, …)` with `s` in memory: store len only; ptr/cap (with write barrier) only after growslice (ssa.go `append(n, inplace=true)`) | no barrier test on the common path | **Missing**: probe `app` (`b.buf = append(b.buf, c)`) does the `rt_write_barrier` test and 3 stores on every call | No (the barrier test is `asm sideeffect`) | L–M cost (as `store_resliced`: Append followed by Assign to the same place; emit the len store on the fast path, ptr/cap+barrier in the grow block). L–M benefit (builders, buffers, fields of slices) |
| 38 | `s = s[:n]` in place, stores len only (ssa.go) | no barrier | **Done**: stmt.rs `store_resliced` | – | – |
| 39 | `append(s, make([]T, n)...)` (assign.go `extendSlice`) | no temporary | **Done**: `Stmt::Extend`, stmt.rs `extend_slice` | – | – |
| 40 | `make` + `copy` → `makeslicecopy` (order.go `orderMakeSliceCopy`) | no zeroing | **Done** (design/o2/07) | – | – |
| 41 | Loops clearing slices/arrays → memclr (range.go `arrayRangeClear`) | – | **Done** (design/o2/08) | – | – |
| 42 | Stack backing store for the first append and variable `make` (ssa.go `append` UseBuf; builtin.go `walkMakeSlice`) | 32-B buffers | **Done**: `MAX_FIRST`=32, `MAX_VARIABLE`=128 (tir/lib.rs), stmt.rs `append`/`make_slice` | – | – |
| 43 | `move2heap` (cmd/compile/internal/slice, go1.26; ssa.go `growsliceBuf`) | appended slice lives on the stack until its only escape, then is copied once | **Missing** (listed in TODO.md and design/03) | No | H cost (exclusivity analysis, `moveSlice*` calls). M benefit for functions that build and return slices |
| 44 | `copy`: memmove / `typedslicecopy` (builtin.go `walkCopy`) | – | **Done**: stmt.rs `Copy` | – | – |
| 45 | `growsliceNoAlias`/`freegc` | frees the old array | n/a: behind GOEXPERIMENT RuntimeFreegc in gc | – | – |
| **Allocation and write barriers** |||||
| 46 | Non-escaping `new`, `&T{}`, closures, method values, maps, slices, defer records on the stack | – | **Done** (crates/escape; `Storage`) | – | – |
| 47 | Size-specialised malloc entry points (ssagen `newObject`) | – | **Done**: emit/barrier.rs `allocate` (`mallocgcTiny/Small*SC*`) | – | – |
| 48 | Write-barrier omission: stack destination, nil or globals into fresh objects, batching of consecutive stores (ssa/writebarrier.go `needwb`, `needWBsrc/dst`) | – | **Done**: barrier.rs `store_to`/`barrier`/`flush_stores` | No (barriers are explicit) | – |
| 49 | No zeroing of fresh memory that is fully written | – | **Partial**: `store_new` and `fill` know new objects are zeroed; LLVM does not know that mallocgc zeroes (`allockind` crashed LLVM 18, TODO.md) | No | – |
| **Control flow, defer, select, closures** |||||
| 50 | select with 0/1 case (+default) → `block`/`chansend1`/`chanrecv2`/`selectnbsend/recv` (select.go `walkSelectCases`) | – | **Done**: stmt.rs `select` | – | – |
| 51 | Open-coded defers | – | **Done** (design/o2/01, 05) | – | – |
| 52 | Direct calls of func literals (closure.go `directClosureCall`); closures without captures are static | – | **Done**: lower/call.rs (Func vs Closure), escape/lib.rs → `Callee::Known` | – | – |
| 53 | Integer switch: binary search, jump table (switch.go `search`, `tryJumpTable`) | – | **LLVM**: SimplifyCFG turns compare chains into `switch`, and codegen makes jump tables | yes | – |
| 54 | Switch whose cases only return constants → table (switch.go `tryLookupTable`) | – | **LLVM**: SimplifyCFG `SwitchToLookupTable` (late simplifycfg in O3) | yes | – |
| 55 | `cheapExpr`/`safeExpr`/`isSimpleName`/`oaslit` (fewer temporaries) | – | **LLVM** (SROA/mem2reg/memcpyopt over dyigo's temporaries) | yes | – |
| **Static initialisation (staticinit)** |||||
| 56 | Static data for literals, `&T{}`, interfaces, func values, slices (`StaticAssign`) | no init code | **Done**: lower/stat.rs `static_data` | – | – |
| 56b | …also through **inlined calls** (`staticAssignInlinedCall`, e.g. `var ErrX = errors.New("x")`), copies of other static vars (`staticcopy`, ONAME), `[]byte("…")` (OSTR2BYTES) | – | **Missing**: these run in init functions (probe: `io.EOF` is a plain variable written by `io.init`) | No | M cost (needs inlining before deciding static data). L benefit (start-up time; the globals could then become read-only constants via design/o2/03) |
| **Intrinsics (ssagen/intrinsics.go)** |||||
| 57 | math/bits, sync/atomic, internal/runtime/atomic, math (Sqrt, Floor, FMA, …), sys (GetCallerPC/SP, Bswap, Prefetch), MulUintptr | – | **Done**: emit/intrinsics.ll, intrinsics_v3.ll | – | – |
| 57b | `bits.RotateLeft{,8,16,32,64}` | `rol` | **Missing** as an intrinsic. With a variable count (probe `rot`), O3 leaves `shl/lshr/select/or`, because dyigo's select for counts ≥ width blocks the rotate match. Constant counts fold | Partly (constant counts only) | L cost (`llvm.fshl`). L benefit |
| **Runtime fast paths** |||||
| 58 | AES-based hashing of strings and memory (runtime asm in gc) | faster map hashing | Open item in TODO.md ("hashes of strings with AES"); not examined here | No | M/M (runtime area) |

## Notes on the verified gaps

- **#4 map append.** gc: `walkAssign` sees `OINDEXMAP = OAPPEND(OINDEXMAP…)`, walks the left side once as `*mapassign(...)`
  and gives the same node to the append. dyigo's lowering (lower/stmt.rs, plain assignment to `Lhs::Map`) evaluates
  `m[k]` with `MapGet`, appends, then does `MapSet`. Probe `main.group`: `mapaccess1_faststr` … `mapassign_faststr`. Order rule
  (gc issue 22881): evaluate the appended values before the mapassign.
- **#37 in-place append.** Probe `main.app`, fast path: three stores plus the `cmpl $0, rt_write_barrier` test and branch.
  gc's inplace path stores only `len` unless it grew. dyigo already recognises the same shape for reslicing (`store_resliced`,
  which compares places with `same`). The append case has to keep the barrier in the grow block.
- **#28/#29 caches.** `rtItab` calls `getitab` on every miss. That is a lock-free hash lookup in `itabTable`, plus a cache
  replacement 1/64 of the time. A site that alternates between types (fmt's `p.arg.(Formatter)`, `switch v := p.arg.(type) { case error: case Stringer: }`) misses most of the time.
  gc 1.22+ uses `runtime.typeAssert`/`runtime.interfaceSwitch` with growing per-site caches. The runtime source used by dyigo
  contains them, so only the compiler side (descriptors in data, the call) would be new.
- **#25.** The fix is local to `iface_data` in emit/expr.rs: if `x.data()` is `Some`, define a constant and return its address,
  as `literal` already does for `@lit.*`.
- **#33.** `eq5` in probe 2: `memcpy` 80 B ×2 to allocas, then `rt_eq(type, a, b)`. `rt_eq` in crates/rt/src/types.rs walks the fields
  at run time (cheap parts first). It is opaque to LLVM, so the copies stay.
- **#57b.** Probe IR of `bits.RotateLeft64(x, k)`: `and 63; shl; sub 64; icmp eq 0; lshr; select; or`, with no `fshl`/`rol`.
  Confirmed in the assembly by the review: `shlx/shrx/cmove/or`, no `rol`.
