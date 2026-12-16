// Calls of assembly functions (ABI0) with arguments and results of several kinds (design/goasm).
package main

import "fmt"

func add(a, b int) int
func add3(a int8, b int64, c int32) (int64, bool)
func pair(s string, x float64) (int, float64)
func sum(xs []int) int
func table() (uint64, uint64)
func nothing()

func main() {
	nothing()
	fmt.Println(add(2, 40))
	fmt.Println(add3(-3, 1<<40, 7))
	fmt.Println(pair("hello", 1.5))
	fmt.Println(sum([]int{1, 2, 3, 4, 5}), sum(nil))
	fmt.Println(table())
	t := 0
	for i := range 100000 {
		t += add(i, 1)
	}
	fmt.Println(t)
}
