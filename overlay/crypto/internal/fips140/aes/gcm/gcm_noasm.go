package gcm

import (
	"crypto/internal/fips140/aes"
	"crypto/internal/fips140/subtle"
	"crypto/internal/impl"
	"unsafe"
)

// GCM with AES-NI and PCLMULQDQ, implemented by crates/rt/src/aes.rs where gc has assembly (design/o4/02b-aes-gcm.md). As gc's
// gcm_asm.go, except that the hash state T between the calls is the runtime's own and the calls go in pieces.

//go:linkname rt_aes_available rt_aes_available
func rt_aes_available() bool

//go:linkname rt_gcm_init rt_gcm_init
//go:noescape
func rt_gcm_init(table unsafe.Pointer, nr int, enc unsafe.Pointer)

//go:linkname rt_gcm_data rt_gcm_data
//go:noescape
func rt_gcm_data(table, p unsafe.Pointer, n int, t unsafe.Pointer)

//go:linkname rt_gcm_crypt rt_gcm_crypt
//go:noescape
func rt_gcm_crypt(table, dst, src unsafe.Pointer, n int, ctr, t unsafe.Pointer, nr int, enc unsafe.Pointer, seal bool)

//go:linkname rt_gcm_finish rt_gcm_finish
//go:noescape
func rt_gcm_finish(table, mask, t unsafe.Pointer, plen, dlen uint64)

var supportsAESGCM = rt_aes_available()

func init() {
	impl.Register("gcm", "AES-NI", &supportsAESGCM)
}

func checkGenericIsExpected() {
	if supportsAESGCM {
		panic("gcm: internal error: using generic implementation despite hardware support")
	}
}

type gcmPlatformData struct {
	productTable [256]byte
}

// The runtime's code has no polls: long messages go in pieces, all but the last a multiple of the block size.
const piece = 64 << 10

func rounds(ks []uint32) int { return len(ks)/4 - 1 }

func initGCM(g *GCM) {
	if !supportsAESGCM {
		return
	}
	ks := aes.EncryptionKeySchedule(&g.cipher)
	rt_gcm_init(unsafe.Pointer(&g.productTable), rounds(ks), unsafe.Pointer(&ks[0]))
}

func gcmAesData(productTable *[256]byte, data []byte, T *[16]byte) {
	for len(data) > 0 {
		n := min(len(data), piece)
		rt_gcm_data(unsafe.Pointer(productTable), unsafe.Pointer(&data[0]), n, unsafe.Pointer(T))
		data = data[n:]
	}
}

func gcmAesCrypt(productTable *[256]byte, dst, src []byte, ctr, T *[16]byte, ks []uint32, seal bool) {
	_ = dst[len(src)-1]
	for len(src) > 0 {
		n := min(len(src), piece)
		rt_gcm_crypt(unsafe.Pointer(productTable), unsafe.Pointer(&dst[0]), unsafe.Pointer(&src[0]), n, unsafe.Pointer(ctr), unsafe.Pointer(T), rounds(ks), unsafe.Pointer(&ks[0]), seal)
		dst, src = dst[n:], src[n:]
	}
}

func gcmAesFinish(productTable *[256]byte, tagMask, T *[16]byte, pLen, dLen uint64) {
	rt_gcm_finish(unsafe.Pointer(productTable), unsafe.Pointer(tagMask), unsafe.Pointer(T), pLen, dLen)
}

func seal(out []byte, g *GCM, nonce, plaintext, data []byte) {
	if !supportsAESGCM {
		sealGeneric(out, g, nonce, plaintext, data)
		return
	}

	var counter, tagMask [gcmBlockSize]byte

	if len(nonce) == gcmStandardNonceSize {
		// Init counter to nonce||1
		copy(counter[:], nonce)
		counter[gcmBlockSize-1] = 1
	} else {
		// Otherwise counter = GHASH(nonce)
		gcmAesData(&g.productTable, nonce, &counter)
		gcmAesFinish(&g.productTable, &tagMask, &counter, uint64(len(nonce)), uint64(0))
	}

	aes.EncryptBlockInternal(&g.cipher, tagMask[:], counter[:])

	var tagOut [gcmTagSize]byte
	gcmAesData(&g.productTable, data, &tagOut)

	if len(plaintext) > 0 {
		gcmAesCrypt(&g.productTable, out, plaintext, &counter, &tagOut, aes.EncryptionKeySchedule(&g.cipher), true)
	}
	gcmAesFinish(&g.productTable, &tagMask, &tagOut, uint64(len(plaintext)), uint64(len(data)))
	copy(out[len(plaintext):], tagOut[:])
}

func open(out []byte, g *GCM, nonce, ciphertext, data []byte) error {
	if !supportsAESGCM {
		return openGeneric(out, g, nonce, ciphertext, data)
	}

	tag := ciphertext[len(ciphertext)-g.tagSize:]
	ciphertext = ciphertext[:len(ciphertext)-g.tagSize]

	// See GCM spec, section 7.1.
	var counter, tagMask [gcmBlockSize]byte

	if len(nonce) == gcmStandardNonceSize {
		// Init counter to nonce||1
		copy(counter[:], nonce)
		counter[gcmBlockSize-1] = 1
	} else {
		// Otherwise counter = GHASH(nonce)
		gcmAesData(&g.productTable, nonce, &counter)
		gcmAesFinish(&g.productTable, &tagMask, &counter, uint64(len(nonce)), uint64(0))
	}

	aes.EncryptBlockInternal(&g.cipher, tagMask[:], counter[:])

	var expectedTag [gcmTagSize]byte
	gcmAesData(&g.productTable, data, &expectedTag)

	if len(ciphertext) > 0 {
		gcmAesCrypt(&g.productTable, out, ciphertext, &counter, &expectedTag, aes.EncryptionKeySchedule(&g.cipher), false)
	}
	gcmAesFinish(&g.productTable, &tagMask, &expectedTag, uint64(len(ciphertext)), uint64(len(data)))

	if subtle.ConstantTimeCompare(expectedTag[:g.tagSize], tag) != 1 {
		return errOpen
	}
	return nil
}
