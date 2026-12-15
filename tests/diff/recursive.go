package main

import (
	"fmt"
	"runtime"
	"strings"
)

// Recursive functions inlined once into their callers; their own calls stay calls.

type Expr interface{ String() string }
type Paren struct{ X Expr }
type And struct{ L, R Expr }
type Lit struct{ V int }

func (p *Paren) String() string { return "(" + p.X.String() + ")" }
func (a *And) String() string   { return a.L.String() + "&" + a.R.String() }
func (l *Lit) String() string   { return fmt.Sprint(l.V) }

func unwrap(e Expr) Expr {
	if p, ok := e.(*Paren); ok {
		return unwrap(p.X)
	}
	return e
}

func split(e Expr) []Expr {
	if a, ok := unwrap(e).(*And); ok {
		return append(split(a.L), split(a.R)...)
	}
	return []Expr{e}
}

func depth(n int) int {
	if n <= 0 {
		pc := make([]uintptr, 64)
		frames := runtime.CallersFrames(pc[:runtime.Callers(1, pc)])
		k := 0
		for {
			f, more := frames.Next()
			if strings.HasPrefix(f.Function, "main.depth") {
				k++
			}
			if !more {
				break
			}
		}
		return k
	}
	return depth(n - 1)
}

func boom(n int) int {
	if n == 0 {
		var p *Lit
		return p.V
	}
	return boom(n-1) + 1
}

func even(n int) bool {
	if n == 0 {
		return true
	}
	return odd(n - 1)
}
func odd(n int) bool {
	if n == 0 {
		return false
	}
	return even(n - 1)
}

type node struct{ l, r *node }

func build(d int) *node {
	if d == 0 {
		return nil
	}
	return &node{build(d - 1), build(d - 1)}
}
func count(n *node) int {
	if n == nil {
		return 0
	}
	return 1 + count(n.l) + count(n.r)
}

func main() {
	e := &Paren{&Paren{&And{&Lit{1}, &Paren{&And{&Lit{2}, &Lit{3}}}}}}
	fmt.Println(unwrap(e), unwrap(&Lit{4}))
	for _, x := range split(e) {
		fmt.Print(x, " ")
	}
	fmt.Println()
	fmt.Println(depth(3), even(10), odd(7), count(build(5)))
	defer func() {
		r := recover()
		buf := make([]byte, 4096)
		n := runtime.Stack(buf, false)
		fmt.Println("recovered:", r, strings.Count(string(buf[:n]), "main.boom"))
	}()
	fmt.Println(boom(3))
}
