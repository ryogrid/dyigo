package runtime

import _ "unsafe" // for go:linkname

// There are no bubbles of package testing/synctest yet. Oracle: synctest.go.

type synctestBubble struct{}

//go:linkname synctest_isInBubble internal/synctest.IsInBubble
func synctest_isInBubble() bool { return false }
