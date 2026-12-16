# O4.2b AES and GCM with AES-NI and PCLMULQDQ

Status: reviewed (see "Review" at the end), being built. Step 2 of item 2 of "O4" in TODO.md (step 1, SHA-256 and SHA-1: design/o4/02-crypto-instructions.md).

## Now

With the tag `purego`, `crypto/internal/fips140/aes` uses its portable code (`aes_noasm.go`, `ctr_noasm.go`: tables of 4 KB, which also
leak the key through the cache) and `aes/gcm` its portable GHASH (`gcm_noasm.go`). On this machine AES-GCM of 8 KiB runs at 182 MB/s in
dyigo and 6260 MB/s in gc (review of step 1). TLS uses AES-GCM for most connections.

## Idea

As for SHA: overlay files that are gc's `aes_asm.go`, `ctr_asm.go` and `gcm/gcm_asm.go` for amd64 (the same variables, `impl.Register`
names and tests of `supportsAES`/`supportsAESGCM`, so that the tests of the packages run both implementations), with the functions that gc
has in assembly declared `//go:linkname ... rt_...` and `//go:noescape`, implemented in crates/rt/src/aes.rs with `core::arch`
(`#[target_feature(enable = "aes,pclmulqdq,sse4.1,ssse3")]`):

- `expandKeyAsm(nr, key, enc, dec)`: the key schedule in the layout of AES-NI (round keys as 16 bytes each in memory order), and the
  decryption keys with `aesimc` in reverse order, as gc's assembly; `encryptBlockAsm`, `decryptBlockAsm`: `aesenc`/`aesenclast`,
  `aesdec`/`aesdeclast` with `nr` rounds (10, 12, 14).
- `ctrBlocks{1,2,4,8}Asm(nr, xk, dst, src, ivlo, ivhi)`: counters `ivhi:ivlo` + i as 128-bit big-endian, encrypted in parallel and xored
  with `src`, as gc's `ctr_amd64.s`.
- `gcmAesInit(productTable, ks)`: H = E(0); the table holds the powers of H needed by the GHASH (H to H^8 and their Karatsuba halves,
  256 bytes), in a layout that only these functions read. `gcmAesData` (GHASH of the additional data into T), `gcmAesEnc`/`gcmAesDec`
  (CTR with the 32-bit counter of GCM and GHASH of the ciphertext, 8 blocks at a time with aggregated reduction), `gcmAesFinish`
  (lengths, final multiplication, xor with the tag mask, byte order of the tag). T between these calls is in the representation of these
  functions (as in gc, where it is byte-reflected); only `gcmAesFinish` writes the final bytes, which is what `seal`/`open` use for the
  counter of nonces that are not 12 bytes long.
- Calls for long inputs in pieces of 64 KiB, since Rust code has no polls (the Go side loops).

All of this is the well-known structure of Intel's white paper on GCM with PCLMULQDQ and of gc's `gcm_amd64.s`; constant time as the
assembly (no tables indexed by secret data).

## Tests

The tests of `crypto/aes`, `crypto/cipher` (GCM and CTR vectors, including nonces of other lengths and short tags),
`crypto/internal/fips140/aes`, `crypto/internal/fips140/aes/gcm`, `crypto/tls` (handshakes and records with AES-GCM), with `impl` switching
implementations; tests/diff: seal and open of lengths 0 to 1000 with keys of 128, 192 and 256 bits, compared with gc; benchmarks against
gc.

## Review

An agent reviewed the design. Taken in:

- dyigo's `internal/cpu` detects nothing (`doinit` is empty), so gc's expressions for `supportsAES` and `supportsAESGCM` would always be
  false: they come from `rt_aes_available()` (detection in Rust), as for SHA; `internal/cpu` stays as it is, since the hash of maps reads
  `X86.HasAES`. `crypto/tls` prefers AES-GCM only if `hasAESGCMHardwareSupport`, which reads the same flags: the overlay of `crypto/tls`
  sets it from the same detection.
- The Go functions keep gc's names as wrappers that call `rt_*` functions taking pointers and lengths, `nr` explicit, `//go:noescape`;
  the bounds checks `&dst[0]` stay in Go.
- The overlay files are named `aes_noasm.go`, `ctr_noasm.go` and `gcm/gcm_noasm.go`, replacing those files, without build constraints,
  and declare `EncryptionKeySchedule`.
- Chunking: gc's `gcmAesData` starts from zero and `gcmAesEnc`/`Dec` do not write the counter back. The Rust contract instead: `Data`
  accumulates into T (every caller passes a zero T), `Enc`/`Dec` write the counter back with its low 32-bit word advanced; the Go side
  calls them in pieces of 64 KiB, all but the last a multiple of 16. CTR needs none (at most 128 bytes per call).
- Raw pointers in Rust (`dst` may equal `src`; `ctrBlocks` loads all of `src` before storing), unaligned loads, tails copied into a buffer
  of 16 bytes, never read past a slice.
- One key expansion loop for all key sizes, SubWord by `aeskeygenassist`, `aesimc` for the decryption keys in gc's layout.
- GHASH of 8 blocks at a time with H to H^8 and one reduction, without gc's special cases.
