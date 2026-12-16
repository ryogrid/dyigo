// A fault in assembly is a panic that can be recovered, as with gc (design/goasm/03).
package main

import "fmt"

func load(p *int) int

func try(p *int) (v int, err any) {
	defer func() { err = recover() }()
	return load(p), nil
}

func main() {
	x := 41
	fmt.Println(try(&x))
	v, err := try(nil)
	fmt.Println(v, err)
}
