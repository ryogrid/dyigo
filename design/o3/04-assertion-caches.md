# O3.4 Caches of several types for assertions to interfaces

Status: reviewed (see "Review" at the end), being built. Item 4 of "O3 What gc does and dyigo did not" in TODO.md; survey/official-optimization-survey 01 #24.

## Now

An assertion or conversion to a non-empty interface type whose dynamic type is not known (`x.(io.Reader)`, `var r io.Reader = rw`
from an interface, the interface cases of type switches) calls `find_itab` (crates/emit/src/expr.rs): each place has a global with
one itab; when the dynamic type matches it, the itab (or the failure, an itab with `Fun[0] == 0`) is used inline; otherwise
`runtime.rtItab` (overlay/runtime/type_dyigo.go) calls `getitab`, a lookup in the global hash table, and replaces the cached itab once in
64 calls. A place that sees several types misses most of the time. In `pgbench -S` goopg spends 0.6% of its cycles in `getitab` and
0.1% in `rtItab`; the gc build 0.04%.

gc (since 1.22) gives each place an `abi.TypeAssert` with a pointer to a cache, a small open-addressed table of (type, itab) pairs
indexed by the hash of the type. The generated code probes it; on a miss it calls `runtime.typeAssert`, which calls `getitab` and, now and
then (about once in 1024 calls, less often as the table grows), builds a larger table with the new pair and installs it with a CAS
(runtime/iface.go `typeAssert`, `buildTypeAssertCache`; ssagen/ssa.go `dottype1`).

## Idea

Use gc's runtime as it is:

- Each place gets a constant-initialised global `abi.TypeAssert { Cache: &runtime.emptyTypeAssertCache, Inter: <interface type>,
  CanFail: true }` (dyigo reports failures itself, `rt_panic_assert`, so the runtime never panics here).
- Inline: `c := atomic load acquire of s.Cache`; `h := load u32 typ.Hash` (offset 16 of the type); `i := h & c.Mask`; loop: `e :=
  &c.Entries[i]` (offset 8 + 16 i); if `e.Typ == typ` the result is `e.Itab` (null when the type does not implement the interface); if
  `e.Typ == 0` miss; else `i = (i + 1) & c.Mask`. The table always has an empty slot, so the loop ends. The probe is a small loop in its own
  blocks; the first probe hits for most places.
- Miss: `call runtime.typeAssert(s, typ)` (CanFail: returns null for a type that does not implement it, or for typ nil).
- A nil dynamic type is checked first (`typ == nil` gives null), before the load of the hash: `typeAssert` must never see a nil type, since
  `buildTypeAssertCache` would read its hash.
- The first probe is straight code; only collisions go to the loop, which gets a poll on its back edge.

`runtime.typeAssert` is added to `CALLED` in crates/lower/src/link.rs (today it is not in the binary), and the TIR global
`runtime.emptyTypeAssertCache` is kept and referenced by its symbol. `rtItab` loses its callers.

Type switches with several interface cases: gc uses `abi.InterfaceSwitch` and `runtime.interfaceSwitch`, a cache from the type to the
case number. dyigo's switches test each interface case with `find_itab`; with the new caches each test is one probe. A cache per switch is
a later step, if profiles show it.

## Correctness

- The tables are immutable once installed; readers load the pointer with acquire, as gc's `atomic.Loadp`; the runtime writes it with a CAS
  (release). Entries of an old table stay valid as long as a reader holds it: itabs are never freed, and the tables are heap objects
  (`mallocgc` in `buildTypeAssertCache`).
- So each site global must be a root of the collector: the emitter adds `{ptr @site, 24, mask of word 0}` to `@go.roots` (which lists only
  TIR globals today), collecting the sites while functions are emitted. Each site stays its own global, so that function units do not depend
  on indices of other units.
- The global is written by the runtime at run time, so it is not read-only (design/o2/03 must not treat it as constant).
- The hash at offset 16 of the type is the one `buildTypeAssertCache` uses (`typ.Hash`).

## Tests

tests/diff: assertions and conversions to interfaces at one place with 1, 2, 5 and 40 dynamic types, of which some do not implement the
interface, in a loop of many thousands of iterations (the tables grow), the nil interface, the comma-ok and the panicking forms, from
empty and non-empty interfaces; goroutines asserting at the same place concurrently; under `DYIGO_GCSTRESS=1`, with tables grown, then `runtime.GC()` and many small allocations, then the assertions again. The test suites; cycles
and instructions of goopg, and the share of `getitab` in the profile of `pgbench -S`.

## Review

An agent reviewed the design. Taken in: the site globals were not roots of the collector, which scans only the globals listed in
`@go.roots`, so a table only they point to would have been freed (today they hold itabs, which are not on the heap); `runtime.typeAssert`
is not in the binary and must be kept; the check of a nil type is required before the hash is read; the first probe straight, so that the
hit path has no poll. It found 1054 call sites of `rtItab` in goopg (about 40 KB more code with the probe, negligible), and as likely
sources of the misses the loops that unwrap catalogs (`cat.(unwrapper)`, one place seeing a wrapper and the inner catalog) and
`fmt.(*pp).handleMethods`. A hit costs one more dependent load than the single entry (the hash of the type); misses stop thrashing.
