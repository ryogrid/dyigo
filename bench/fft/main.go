// Command fftbench times fast Fourier transforms in pure Go on generated data.
//
// The data is a sum of sinusoids plus Gaussian noise from a fixed seed, so every run computes the same thing. Two radix-2 FFTs are
// timed: one on []complex128 and one on separate []float64 slices for the real and imaginary parts. Each is checked by a forward and
// inverse transform (round-trip error) and by Parseval's theorem, and the spectrum's strongest bins are printed, so that the output
// of binaries from different compilers can be compared.
package main

import (
	"flag"
	"fmt"
	"math"
	"math/cmplx"
	"math/rand/v2"
	"os"
	"sort"
	"time"
)

// Plan holds what a transform of size n needs: the bit-reversal permutation and the twiddle factors.
type Plan struct {
	n       int
	rev     []int32
	twiddle []complex128 // exp(-2πik/n), k < n/2
	wre     []float64
	wim     []float64
}

func NewPlan(n int) *Plan {
	if n < 2 || n&(n-1) != 0 {
		panic("size must be a power of two")
	}
	bits := 0
	for 1<<bits < n {
		bits++
	}
	p := &Plan{n: n, rev: make([]int32, n), twiddle: make([]complex128, n/2), wre: make([]float64, n/2), wim: make([]float64, n/2)}
	for i := range n {
		r := 0
		for b := range bits {
			if i>>b&1 != 0 {
				r |= 1 << (bits - 1 - b)
			}
		}
		p.rev[i] = int32(r)
	}
	for k := range n / 2 {
		s, c := math.Sincos(-2 * math.Pi * float64(k) / float64(n))
		p.twiddle[k] = complex(c, s)
		p.wre[k], p.wim[k] = c, s
	}
	return p
}

// Transform computes the DFT of x in place; inverse computes n times the inverse DFT.
func (p *Plan) Transform(x []complex128, inverse bool) {
	n := p.n
	for i, r := range p.rev {
		if int(r) > i {
			x[i], x[r] = x[r], x[i]
		}
	}
	for size := 2; size <= n; size <<= 1 {
		half, step := size/2, n/size
		for start := 0; start < n; start += size {
			for k := range half {
				w := p.twiddle[k*step]
				if inverse {
					w = cmplx.Conj(w)
				}
				a, b := x[start+k], x[start+k+half]*w
				x[start+k], x[start+k+half] = a+b, a-b
			}
		}
	}
}

// TransformSplit is Transform on separate real and imaginary parts.
func (p *Plan) TransformSplit(re, im []float64, inverse bool) {
	n := p.n
	re, im = re[:n], im[:n]
	for i, r := range p.rev {
		if int(r) > i {
			re[i], re[r] = re[r], re[i]
			im[i], im[r] = im[r], im[i]
		}
	}
	sign := 1.0
	if inverse {
		sign = -1
	}
	for size := 2; size <= n; size <<= 1 {
		half, step := size/2, n/size
		for start := 0; start < n; start += size {
			ar, ai := re[start:start+half], im[start:start+half]
			br, bi := re[start+half:start+size], im[start+half:start+size]
			for k := range ar {
				wr, wi := p.wre[k*step], sign*p.wim[k*step]
				tr := br[k]*wr - bi[k]*wi
				ti := br[k]*wi + bi[k]*wr
				br[k], bi[k] = ar[k]-tr, ai[k]-ti
				ar[k], ai[k] = ar[k]+tr, ai[k]+ti
			}
		}
	}
}

// Signal generates n samples: three sinusoids plus N(0, 0.5²) noise.
func Signal(n int, seed uint64) []complex128 {
	r := rand.New(rand.NewPCG(seed, seed^0x9e3779b97f4a7c15))
	x := make([]complex128, n)
	for i := range x {
		t := float64(i) / float64(n)
		v := math.Sin(2*math.Pi*50*t) + 0.5*math.Sin(2*math.Pi*120*t+0.3) + 0.25*math.Cos(2*math.Pi*(float64(n)/8)*t)
		x[i] = complex(v+0.5*r.NormFloat64(), 0.5*r.NormFloat64())
	}
	return x
}

// sink keeps the results of the timed loops, which are printed with the times.
var sink float64

type result struct {
	name     string
	n, reps  int
	perFFT   time.Duration
	maxErr   float64 // round trip
	parseval float64 // relative difference of energies
	peaks    []int
	checksum float64
}

func energy(x []complex128) float64 {
	e := 0.0
	for _, v := range x {
		e += real(v)*real(v) + imag(v)*imag(v)
	}
	return e
}

func peaks(x []complex128, k int) []int {
	idx := make([]int, len(x))
	for i := range idx {
		idx[i] = i
	}
	sort.SliceStable(idx, func(a, b int) bool { return cmplx.Abs(x[idx[a]]) > cmplx.Abs(x[idx[b]]) })
	top := append([]int(nil), idx[:k]...)
	sort.Ints(top)
	return top
}

func run(name string, n, reps int, split bool) result {
	p := NewPlan(n)
	orig := Signal(n, uint64(n))
	x := make([]complex128, n)
	re, im := make([]float64, n), make([]float64, n)
	load := func() {
		if split {
			for i, v := range orig {
				re[i], im[i] = real(v), imag(v)
			}
		} else {
			copy(x, orig)
		}
	}
	store := func() {
		if split {
			for i := range x {
				x[i] = complex(re[i], im[i])
			}
		}
	}
	fft := func(inverse bool) {
		if split {
			p.TransformSplit(re, im, inverse)
		} else {
			p.Transform(x, inverse)
		}
	}
	// Correctness, untimed.
	load()
	fft(false)
	store()
	spec := append([]complex128(nil), x...)
	parseval := math.Abs(energy(spec)/float64(n)-energy(orig)) / energy(orig)
	fft(true)
	store()
	maxErr := 0.0
	for i := range x {
		maxErr = max(maxErr, cmplx.Abs(x[i]/complex(float64(n), 0)-orig[i]))
	}
	sum := 0.0
	for i, v := range spec {
		sum += float64(i%7+1) * cmplx.Abs(v)
	}
	// Timing: pairs of forward and inverse transforms, which keeps the values bounded.
	load()
	start := time.Now()
	for range reps {
		fft(false)
		fft(true)
		if split {
			s := 1 / float64(n)
			for i := range re {
				re[i] *= s
				im[i] *= s
			}
		} else {
			s := complex(1/float64(n), 0)
			for i := range x {
				x[i] *= s
			}
		}
	}
	el := time.Since(start)
	store()
	sink += energy(x) // the timed results are used
	return result{name, n, reps, el / time.Duration(2*reps), maxErr, parseval, peaks(spec, 6), sum}
}

func main() {
	timing := flag.Bool("time", true, "print the time per transform (leave out to compare outputs)")
	scale := flag.Int("scale", 1, "multiply the repetitions")
	flag.Parse()
	cases := []struct {
		logn, reps int
	}{{10, 20000}, {14, 1000}, {18, 40}, {20, 8}}
	var total time.Duration
	for _, split := range []bool{false, true} {
		name := "complex128"
		if split {
			name = "split"
		}
		for _, c := range cases {
			r := run(name, 1<<c.logn, c.reps**scale, split)
			total += r.perFFT * time.Duration(2*r.reps)
			fmt.Printf("%-10s n=2^%-2d err=%.1e parseval=%.1e peaks=%v checksum=%.6e", r.name, c.logn, r.maxErr, r.parseval, r.peaks, r.checksum)
			if *timing {
				fmt.Printf(" reps=%d per_fft=%v", r.reps, r.perFFT)
			}
			fmt.Println()
			if r.maxErr > 1e-9 || r.parseval > 1e-9 {
				fmt.Fprintln(os.Stderr, "FAIL: inaccurate transform")
				os.Exit(1)
			}
		}
	}
	if *timing {
		fmt.Printf("total %v (energy after the timed loops %.3e)\n", total, sink)
	}
}
