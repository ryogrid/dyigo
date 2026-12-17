// Parameters that every caller sets to the same literal, and parameters never read, whose arguments are still evaluated
// (design/o5/05, o5/06).

package main

import "fmt"

var log []string

func note(s string) int {
	log = append(log, s)
	return len(s)
}

//go:noinline
func scale(x int, verbose bool, base int) int {
	if verbose {
		fmt.Println("scale", x)
	}
	return x * base
}

//go:noinline
func ignore(a int, unused int, p *int) int { return a + 1 }

func get(m map[string]int, k string) int { return m[k] }

func main() {
	s := 0
	for i := range 5 {
		s += scale(i, false, 10)
	}
	fmt.Println(s, scale(3, false, 10))
	var n *int
	fmt.Println(ignore(1, note("side effect"), n), ignore(2, note("again"), &s), log)
	defer func() { fmt.Println("recovered:", recover() != nil, log) }()
	var m map[string]int
	ignore(3, get(m, "x")+[]int{1}[len(log)], nil) // the argument panics: index out of range
}
