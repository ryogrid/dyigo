// Assembly that calls Go functions and uses Go variables (design/goasm/03, 04).
package main

import (
	"fmt"
	"runtime"
	"strings"
)

var counter int
var label = "x"

// Calls twice(n), adds counter, increments counter.
func callTwice(n int) int

// Calls describe(n) and returns its string.
func callDescribe(n int) string

func twice(n int) int {
	if n < 0 {
		panic("negative")
	}
	return 2 * n
}

func describe(n int) string {
	s := strings.Repeat(label, n)
	runtime.GC()
	return fmt.Sprint(len(s), ":", s)
}

func try(n int) (r int, err any) {
	defer func() { err = recover() }()
	return callTwice(n), nil
}

func main() {
	counter = 100
	fmt.Println(callTwice(21), counter)
	fmt.Println(callDescribe(3), callDescribe(0))
	fmt.Println(try(5))
	fmt.Println(try(-1))
	total := 0
	for i := range 1000 {
		total += callTwice(i)
	}
	fmt.Println(total, counter)
}
