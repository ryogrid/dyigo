# O4.2 Cryptography with the instructions of the processor

Status: reviewed (see "Review" at the end); step 1 being built. Item 2 of "O4" in TODO.md.

## Now

dyigo builds every package with the tag `purego` (crates/load/src/tags.rs), because it has no assembler: the packages of `crypto` use
their portable Go code. gc uses assembly on amd64: SHA-NI for SHA-256 and SHA-1 (`blockSHANI`), AVX2 for SHA-512, AES-NI for AES and
PCLMULQDQ for GCM, and others. The portable code is several times slower (SHA-256 by about 4 to 5 times on a processor with SHA-NI;
AES-GCM by more than 10). goopg under the benchmarks does not hash or encrypt (authentication is `trust`, no TLS), so this is for general
programs: TLS servers and clients, checksums of content, password hashing (SCRAM-SHA-256 in PostgreSQL clients and servers).

There is a precedent: `hash/crc32` (overlay/hash/crc32/crc32_otherarch.go and crates/rt/src/crc32.rs), where the overlay calls functions
of the Rust runtime written with `core::arch` and `#[target_feature]`, chosen at run time by `is_x86_feature_detected!`.

## Idea

The same for the block functions, first SHA-256 and SHA-1 (step 1 of this item), then AES and GCM (step 2, its own design):

- crates/rt/src/sha.rs: `rt_sha256_available()`, `rt_sha256_blocks(state: *mut [u32; 8], p: *const u8, n: usize)` with
  `#[target_feature(enable = "sha,sse4.1,ssse3")]`, the usual sequence of `_mm_sha256rnds2_epu32`, `_mm_sha256msg1_epu32`,
  `_mm_sha256msg2_epu32` over blocks of 64 bytes (as gc's `blockSHANI` and Intel's reference); the same for SHA-1 with
  `_mm_sha1rnds4_epu32`, `_mm_sha1nexte_epu32`, `_mm_sha1msg1/2_epu32`.
- overlay/crypto/internal/fips140/sha256/sha256block_dyigo.go: `block(dig, p)` calls `rt_sha256_blocks(&dig.h, &p[0], len(p))`
  for the whole blocks when available, else `blockGeneric`; `impl.Register("sha256", "SHA-NI", &useSHANI)` as gc, so that the tests of
  the package run both implementations. The same in overlay/crypto/sha1.
- The FIPS module: the files are in `crypto/internal/fips140`, whose integrity check covers the code of gc's object files; dyigo does
  not run that check (no `fips140=on` support), so overlay files there are fine. To be confirmed by the review.

## Tests

The tests of `crypto/sha256`, `crypto/sha1`, `crypto/internal/fips140/sha256`, `crypto/hmac`, `crypto/tls` (handshakes hash), with
`impl` switching between the implementations; tests/diff: digests of lengths 0 to 1000 and of 1 MB, compared with gc; benchmarks
`BenchmarkHash8K` and others against gc.

## Review

An agent reviewed the design and measured on this machine (Zen 3, MB/s, gc with assembly / gc with purego / dyigo): SHA-256 of 8 KiB
2342 / 288 / 393, of 64 bytes 744 / 139 / 194; SHA-1 of 8 KiB 2478 / 515 / 878; AES-GCM of 8 KiB 6260 / 173 / 182. So dyigo is 6 times
behind on SHA-256, 2.8 on SHA-1 and 34 on GCM; GCM is step 2, with its own design (purego AES also uses tables, which leak by timing).

Taken in: `block` tests the variable registered with `impl.Register` (`useSHANI = rt_sha256_available()`), so that the tests' pass of the
base implementation runs the portable code; the declarations of the Rust functions get `//go:noescape` and take `unsafe.Pointer`, or the
digests that `Sum256` keeps on the stack would move to the heap; SHA-1 calls Rust in pieces of 64 KiB (as SHA-256 already does in
`Write`), since the Rust code has no polls; the tests of the implementations are in `crypto/sha256` and `crypto/sha1`. The FIPS module
is not a concern: under `purego` `fips140=on` already refuses to start, and dyigo emits no `go:fipsinfo`.
