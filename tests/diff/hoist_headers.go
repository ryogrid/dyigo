// Fields and globals read in loops are read once before them when nothing in the loop can change them
// (design/llvm-hints/07).

package main

import (
	"fmt"
	"unsafe"
)

type plan struct {
	wre, wim []float64
	n        int
}

func (p *plan) butterfly(re, im []float64, half, step int) {
	ar, ai := re[:half], im[:half]
	br, bi := re[half:2*half], im[half:2*half]
	for k := range ar {
		wr, wi := p.wre[k*step], p.wim[k*step]
		tr := br[k]*wr - bi[k]*wi
		ti := br[k]*wi + bi[k]*wr
		br[k], bi[k] = ar[k]-tr, ai[k]-ti
		ar[k], ai[k] = ar[k]+tr, ai[k]+ti
	}
}

type buf struct {
	b []int
	k int
}

func (s *buf) scale() {
	for i := range s.b {
		s.b[i] *= s.k
	}
}

// A limit in a field.
func (s *buf) prefix() int {
	t := 0
	for i := 0; i < s.k; i++ {
		t += s.b[i]
	}
	return t
}

// The slice written overlaps the struct read: the loop as it was.
type words struct {
	a [8]int
	w []int
}

func overlap() []int {
	x := &words{}
	x.w = []int{1, 2, 3, 4}
	alias := unsafe.Slice((*int)(unsafe.Pointer(x)), 11) // a, and the header of w
	for i := range x.w {
		alias[i] = x.w[i] * 10
		alias[8+0] = alias[8+0] // the header of w, unchanged
	}
	return x.a[:4]
}

// Overlap with another field than the one read: still the fast loop.
func otherField() []int {
	x := &words{w: []int{5, 6, 7}}
	for i := range x.w {
		x.a[i] = x.w[i] // a store through x: not a candidate
	}
	out := x.a[:3]
	y := &words{w: []int{1, 2}}
	dst := y.a[:2]
	for i := range dst {
		dst[i] = y.w[i] + 1 // y.a overlaps *y, but not y.w
	}
	return append(out, y.a[:2]...)
}

// Nil: no rounds, no panic; with rounds, a panic.
func nilCases() (string, string) {
	var p *buf
	a := fmt.Sprint(func() (r int) {
		var empty []int
		for i := range empty {
			r += p.b[i]
		}
		return
	}())
	b := func() (r string) {
		defer func() { r = fmt.Sprint(recover()) }()
		x := []int{1}
		for i := range x {
			x[i] += p.k
		}
		return "no panic"
	}()
	return a, b
}

// The loop assigns the field: not a candidate.
func assigns(s *buf) int {
	t := 0
	for i := 0; i < 3; i++ {
		t += len(s.b)
		s.b = s.b[1:]
	}
	return t
}

// Stores to a slice in an element: not a candidate.
type row struct{ cells []int }

func nested(rows []row, p *buf) {
	for i := range rows {
		rows[i].cells[0] = p.k
	}
}

var table = []float64{1, 2, 3, 4}

func global(out []float64) {
	for i := range out {
		out[i] = table[i] * 2
	}
}

func main() {
	n := 8
	p := &plan{wre: make([]float64, n/2), wim: make([]float64, n/2)}
	for k := range n / 2 {
		p.wre[k], p.wim[k] = float64(k)/4, -float64(k)/8
	}
	re, im := make([]float64, n), make([]float64, n)
	for i := range n {
		re[i], im[i] = float64(i), float64(n-i)
	}
	p.butterfly(re, im, 4, 1)
	fmt.Println(re, im)
	s := &buf{b: []int{1, 2, 3, 4, 5}, k: 3}
	s.scale()
	fmt.Println(s.b, s.prefix())
	fmt.Println(overlap(), otherField())
	fmt.Println(nilCases())
	fmt.Println(assigns(&buf{b: []int{1, 2, 3, 4}}))
	rows := []row{{[]int{0}}, {[]int{0}}}
	nested(rows, &buf{k: 9})
	fmt.Println(rows)
	out := make([]float64, 4)
	global(out)
	fmt.Println(out)
}
