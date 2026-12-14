package runtime

import _ "unsafe" // for go:linkname

// See timestub.go and time_nofake.go of the oracle.

//go:linkname time_now time.now
func time_now() (sec int64, nsec int32, mono int64) {
	s, n := rt_walltime()
	return s, int32(n), nanotime()
}

var haveHighResSleep = true // for tests of package time
