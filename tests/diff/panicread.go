// Calls that only panic are memory(read) (design/o5/01): stores in front of a function that panics stay, and deferred functions
// see them, with and without recover.

package main

type T struct{ a int; s []int }

var g int

//go:noinline
func get(t *T, i int) int { return t.a + t.s[i] }

func viaNil() (r int) {
	defer func() {
		recover()
		r = g
	}()
	g = 1
	x := get(nil, 0) // panics: nil
	g = 2
	return x
}

func viaIndex(t *T) (r int) {
	defer func() {
		recover()
		r = g
	}()
	g = 3
	x := get(t, 5) // panics: index
	g = 4
	return x
}

func local() (r int) {
	v := 10
	p := &v
	defer func() {
		recover()
		r = *p
	}()
	v = 11
	x := get(nil, 0)
	v = 12
	return x
}

func twice(t *T) int {
	g = 5
	a := get(t, 1)
	g = 6
	b := get(t, 1)
	return a + b + g
}

func main() {
	println(viaNil(), viaIndex(&T{a: 1, s: []int{1}}), local(), twice(&T{a: 1, s: []int{1, 2}}))
	func() {
		defer func() { println("recovered", recover() != nil, g) }()
		g = 7
		get(nil, 0)
		g = 8
	}()
}
