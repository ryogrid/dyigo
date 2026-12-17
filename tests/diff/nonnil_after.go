// After a call of a function that dereferences a parameter first, the argument is not nil (design/o5/04); checks elsewhere stay.

package main

import "fmt"

type T struct {
	a   int
	big [8000]byte
	z   int
}

//go:noinline
func first(t *T) int { return t.a }

//go:noinline
func later(t *T, c bool) int {
	if c {
		return 0
	}
	return t.a
}

//go:noinline
func twoLevels(t *T) int { return first(t) + 1 }

//go:noinline
func noDeref(t *T) bool { return t == nil }

func use(t *T, c bool) (r int) {
	defer func() {
		if e := recover(); e != nil {
			r = -1
		}
	}()
	n := later(t, c) // t may be nil here
	return n + t.z   // must still be checked
}

func use2(t *T) (r int) {
	defer func() {
		if e := recover(); e != nil {
			r = -2
		}
	}()
	n := first(t)
	return n + t.z // t is not nil if first returned
}

func use3(t *T, k int) (r int) {
	defer func() {
		if e := recover(); e != nil {
			r = -3
		}
	}()
	if k > 0 {
		goto skip
	}
	r = twoLevels(t)
skip:
	return r + t.z // reached by the jump without the call: checked
}

func use4(t *T, c bool) (r int) {
	defer func() {
		if e := recover(); e != nil {
			r = -4
		}
	}()
	if c {
		r = first(t)
	} else {
		r = 5
	}
	return r + t.z // the call was in one branch only: checked
}

func main() {
	t := &T{a: 1, z: 2}
	fmt.Println(use(nil, true), use(t, true), use2(nil), use2(t), use3(nil, 1), use3(t, 0), use4(nil, false), use4(t, true), noDeref(nil))
}
