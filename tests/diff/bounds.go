package main

import (
	"fmt"
	"math"
)

// Loops of which there is a version without checks: the same results and the same panics.

func try(name string, f func() int64) {
	defer func() {
		if e := recover(); e != nil {
			fmt.Println(name, "panic:", e, state)
		}
	}()
	state = 0
	r := f()
	fmt.Println(name, r, state)
}

var state int64 // what the loop has done before a panic

//go:noinline
func up(s []int64, a, n int) (t int64) {
	for i := a; i < n; i++ {
		t += s[i]
		state = t
	}
	return
}

//go:noinline
func upTo(s []int64, a, n int) (t int64) {
	for i := a; i <= n; i++ {
		t += s[i]
	}
	return
}

//go:noinline
func step(s []int64, a, n int) (t int64) {
	for i := a; i < n; i += 3 {
		t += s[i+2] - s[i]
		state++
	}
	return
}

//go:noinline
func behind(s []int64, a, n int) (t int64) {
	for i := a; i < n; i++ {
		t += s[i-2] * s[i+1]
		state++
	}
	return
}

//go:noinline
func two(a, b []int64) (t int64) {
	for i := range a {
		t += a[i] * b[i]
		state++
	}
	return
}

//go:noinline
func changes(s []int64, n int) (t int64) {
	for i := 0; i < n; i++ {
		t += s[i]
		if t > 20 {
			s = s[:i]
		}
	}
	return
}

//go:noinline
func shrinks(s []int64) (t int64) {
	for i := 0; i < len(s); i++ {
		t += s[i]
		s = s[:len(s)-1]
	}
	return
}

//go:noinline
func jumps(s []int64, n int) (t int64) {
	for i := 0; i < n; i++ {
		if s[i]%2 == 0 {
			i++
			continue
		}
		t += s[i]
	}
	return
}

//go:noinline
func limit(s []int64, n int) (t int64) {
	for i := 0; i < n; i++ {
		t += s[i]
		n--
	}
	return
}

//go:noinline
func leaves(s []int64, n int) int64 {
outer:
	for j := range 3 {
		for i := 0; i < n; i++ {
			switch {
			case s[i] == 5:
				continue outer
			case j == 2 && s[i] == 4:
				break outer
			case s[i] > 100:
				return int64(i)
			}
			state += s[i]
		}
	}
	return -1
}

//go:noinline
func text(s string, n int) (t int64) {
	for i := 0; i < n; i++ {
		if s[i] == 'l' {
			t++
		}
	}
	return
}

//go:noinline
func array(a [8]int64, n int) (t int64) {
	for i := 0; i < n; i++ {
		t += a[i]
	}
	return
}

type matrix struct {
	rows, cols int
	data       []int64
	fixed      [4][4]int64
}

//go:noinline
func (m matrix) sum(r int) (t int64) {
	for i := 0; i < m.cols; i++ {
		t += m.data[i] + m.fixed[r][i]
	}
	return
}

//go:noinline
func (m *matrix) sumPtr() (t int64) {
	for i := 0; i < m.cols; i++ {
		t += m.data[i]
	}
	return
}

//go:noinline
func own(s []int64) (t int64) {
	for i := 0; i < len(s); i++ {
		i := i * 2
		t += s[i]
	}
	return
}

//go:noinline
func swap(a, b []int64, n int) (t int64) {
	for i := 0; i < n; i++ {
		t += a[i]
		a, b = b, a
	}
	return
}

//go:noinline
func aliased(s []int64, n int) (t int64) {
	p := &s
	for i := 0; i < n; i++ {
		t += s[i]
		if i == 3 {
			*p = (*p)[:2]
		}
	}
	return
}

//go:noinline
func funcs(s []int64) (f []func() int) {
	for i := 0; i < len(s); i++ {
		if s[i] > 5 {
			f = append(f, func() int { return i })
		}
	}
	return
}

//go:noinline
func small(s []int64, n int8) (t int64) {
	for i := int8(0); i < n; i++ {
		t += s[i]
	}
	return
}

//go:noinline
func sort(s []int64) {
	for i := 1; i < len(s); i++ {
		for j := i; j > 0 && s[j] < s[j-1]; j-- {
			s[j], s[j-1] = s[j-1], s[j]
		}
	}
}

func main() {
	s := []int64{1, 2, 3, 4, 5, 6, 7, 8, 9, 10}
	for _, a := range []int{0, 1, 2, 3, 9, 10, 11, -1, -2, math.MinInt} {
		for _, n := range []int{0, 1, 7, 8, 9, 10, 11, 12, -1, math.MaxInt, math.MinInt, math.MinInt + 1} {
			if a == math.MinInt && n != a {
				continue
			}
			name := fmt.Sprint(a, " ", n, " ")
			try(name+"up", func() int64 { return up(s, a, n) })
			try(name+"upTo", func() int64 { return upTo(s, a, n) })
			try(name+"step", func() int64 { return step(s, a, n) })
			try(name+"behind", func() int64 { return behind(s, a, n) })
		}
	}
	for _, n := range []int{0, 5, 7, 8, 9, 10, 11} {
		name := fmt.Sprint(n, " ")
		try(name+"nil", func() int64 { return up(nil, 0, n) })
		try(name+"changes", func() int64 { return changes(s, n) })
		try(name+"jumps", func() int64 { return jumps(s, n) })
		try(name+"limit", func() int64 { return limit(s, n) })
		try(name+"leaves", func() int64 { return leaves(s, n) })
		try(name+"leaves", func() int64 { return leaves(s[:4], n) })
		try(name+"text", func() int64 { return text("hello world"[:10], n) })
		try(name+"array", func() int64 { return array([8]int64{7: 3}, n) })
		try(name+"swap", func() int64 { return swap(s, s[:6], n) })
		try(name+"aliased", func() int64 { return aliased(s, n) })
		try(name+"small", func() int64 { return small(s, int8(n)) })
		m := matrix{cols: n, data: s}
		try(name+"matrix", func() int64 { return m.sum(1) + m.sumPtr() })
		if n <= len(s) {
			try(name+"two", func() int64 { return two(s, s[:n]) })
		}
	}
	try("matrix", func() int64 { return matrix{cols: 4, data: s, fixed: [4][4]int64{1: {1, 2, 3, 4}}}.sum(1) })
	try("matrix", func() int64 { return matrix{cols: 4, data: s}.sum(5) })
	try("shrinks", func() int64 { return shrinks(s) })
	try("own", func() int64 { return own(s) })
	for _, f := range funcs(s) {
		fmt.Print(f(), " ")
	}
	r := []int64{5, 2, 9, 1, 3}
	sort(r)
	fmt.Println(r)
}
