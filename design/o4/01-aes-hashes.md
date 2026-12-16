# O4.1 Hashes with AES

Status: dropped after review: gc's AES hash costs as much per transaction as dyigo's portable one (see "Review"). Item 1 of "O4" in TODO.md.

## Now

Maps hash their keys with `internal/runtime/maps.MemHash`, `MemHash32`, `MemHash64` and `StrHash` (also `runtime.memhash`, `strhash`,
`hash/maphash`). gc implements them with AES-NI in assembly (`memhash_amd64.s`, `memhash_nosimd_amd64.s`) when the processor has AES,
SSSE3 and SSE4.1 (`AlgInit` sets `UseAeshash`). dyigo has no assembly: `overlay/internal/runtime/maps/memhash_dyigo.go` replaces all
four by the portable `memHashFallback` (wyhash-like). In the profile of goopg under `pgbench -S`, `memHashFallback` takes 1.2 % of the
cycles, besides `mapaccess2_faststr` (3.1 %), which calls it.

## Idea

Port gc's assembly to LLVM IR, as other assembly is (`crates/emit/src/intrinsics*.ll`):

- `memHash32AES(k, seed)` and `memHash64AES(k, seed)`: the state `{seed, k}` (k zero-extended to 64 bits for 32), three
  `llvm.x86.aesni.aesenc` rounds with the round keys `aeskeysched[0:16]`, `[16:32]`, `[32:48]`, the low 64 bits. Intrinsics, inlined.
- `memHashAES(p, seed, s)`: the same steps as `aeshashbody` in `memhash_amd64.s`: the seed in the low word, the length repeated in the
  high 4 halfwords, xor `aeskeysched[0:16]`, one round; then by length: 0; 1 to 15 (a load of 16 bytes that does not cross a page,
  masked, or one ending at the last byte, shuffled with `pshufb`, with gc's tables `masks` and `shifts`); 16; 17 to 32; 33 to 64; 65 to
  128; 129 and more (a loop over blocks of 128 bytes after the last, possibly overlapping, block). The intrinsic does 0 to 16 bytes inline
  and calls an out-of-line function (`rt_aeshash`, IR in crates/emit/src/runtime.rs) for longer ones, to keep the code at each map
  access small.
- The functions get the target features `+aes,+ssse3,+sse4.1`; they are only called when `UseAeshash` is set at run time, as in gc.
  They are in an intrinsics file used at the levels whose features include AES (`zen3` and `native` on such a machine); at others the Go
  bodies in the overlay (the fallback) stay, which is consistent since every hash of the process goes through the same functions.
- `memhash_dyigo.go` keeps only the Go bodies of `memHashAES`, `memHash32AES`, `memHash64AES` (calling the fallbacks), so that gc's
  `MemHash` and the like with their test of `UseAeshash` are used, and `memHashAESImplemented` is true.

Reading past the end of a key: like gc, only within the 16 bytes that do not cross a page (the test of the address against `0xff0`).
LLVM must not see this as undefined: the load is `load <16 x i8>` from a pointer it knows nothing about, through an opaque function
(out of line) or with `!nontemporal`-free plain IR; the load of 16 bytes at `p` for a key of fewer bytes is the same as gc's and does
not fault. To keep LLVM from reasoning about the object size, the small path is in the out-of-line function too, unless the review
finds a safe way to inline it.

## Tests

tests/diff: maps with string keys of every length from 0 to 300 (including keys that end at the end of a page: a string from an `mmap`ed
page), int32, int64 and struct keys, `maphash` values compared for equality of equal inputs (not values: the seed is random), and
lookups of many keys (no excess collisions: the number of probes is not observable, so only results); `hash/maphash` tests of the
library; the map tests of `runtime` and `internal/runtime/maps`. `GODEBUG` has no switch for the hash; a run on a processor without AES
cannot be had, so the fallback path is tested at `-march=v1`. Cycles of goopg under `pgbench -S`.

## Review

An agent compared the profiles of goopg under `pgbench -S` built by gc and by dyigo: gc spends 1.08 % of its cycles in `memHashAES` and
0.14 % in `memHash32AES`/`memHash64AES`, dyigo 1.17 % in `memHashFallback`; per transaction that is about 4.05 and 4.09 thousand cycles.
Nearly all keys are shorter than 16 bytes, where both are a short chain of dependent instructions (three `aesenc` against `mulx`). The
only gain would be inlining the path for short keys into the map access, about 0.1 % of the cycles. Not built.

It also found what the build would have had to get right, kept here for a later attempt: a load of 16 bytes past the end of a key is
undefined behaviour in LLVM IR wherever it is (inline assembly or in-bounds loads of 8, 4 and 1 bytes instead); `-march=native` on
machines with AVX-512 chooses level 4, whose features lack AES, so the choice of the file needs its own flag shared by lowering and
emission; `checkMasksAndShiftsAlignment` must stay in the overlay; the Go bodies of `memHash*AES` must call the fallbacks directly, or
they recurse through `MemHash`; a known-answer test against gc with the same key schedule.
