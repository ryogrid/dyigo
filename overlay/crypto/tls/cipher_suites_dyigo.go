package tls

import _ "unsafe"

// dyigo's internal/cpu detects nothing; crypto/internal/fips140/aes/gcm uses AES-NI when the runtime finds it (design/o4/02b-aes-gcm.md).

//go:linkname rt_aes_available rt_aes_available
func rt_aes_available() bool

// Keep in sync with crypto/internal/fips140/aes/gcm.supportsAESGCM.
var hasGCMAsmAMD64 = rt_aes_available()
