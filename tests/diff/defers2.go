package main

import (
	"errors"
	"fmt"
	"io"
)

// Deferred interface methods and func values none of which can recover in this program: no checkpoint for them. A function
// literal that recovers is deferred directly, which makes no func value.

type res struct{ name string }

func (r *res) Close() error { fmt.Println("close", r.name); return nil }

type other struct{}

func (other) Close() error { return errors.New("other") }

//go:noinline
func useCloser(c io.Closer) (n int) {
	defer c.Close()
	return 1
}

//go:noinline
func useFunc(f func()) (n int) {
	defer f()
	n = 2
	return
}

//go:noinline
func panics(c io.Closer) (n int) {
	defer c.Close()
	panic("panics")
}

//go:noinline
func catch(f func()) (msg string) {
	defer func() {
		if e := recover(); e != nil {
			msg = fmt.Sprint("recovered ", e)
		}
	}()
	f()
	return "none"
}

func main() {
	fmt.Println(useCloser(&res{"a"}), useCloser(other{}))
	cleanup := func() { fmt.Println("cleanup") }
	fmt.Println(useFunc(cleanup), useFunc(func() { fmt.Println("second") }))
	fmt.Println(catch(func() { panics(&res{"b"}) }))
}
