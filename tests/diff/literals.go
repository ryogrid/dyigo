package main

import "fmt"

type C struct {
	from, to string
	n        int
	f        float32
	g        func(int) int
}

func dbl(x int) int { return 2 * x }

//go:noinline
func look(s string) string {
	codes := []C{{"YYYY", "2006", 1, 1.5, dbl}, {"YY", "06", 2, 0, nil}, {"MON", "Jan", 3, -1, dbl}}
	for _, c := range codes {
		if c.from == s {
			if c.g != nil {
				return fmt.Sprint(c.to, c.f, c.g(c.n))
			}
			return c.to
		}
	}
	return ""
}

//go:noinline
func mut(i int) []int { x := []int{1, 2, 3, 4, 5, 6, 7, 8, 9, 10}; x[i] *= 2; return x }

//go:noinline
func app(i int) []int { x := []int{1, 2, 3}; return append(x, i) }

var keep []string

//go:noinline
func esc() []string { x := []string{"a", "b", "c", "d", "e"}; keep = x; return x }

//go:noinline
func arr(i int) [12]int { x := [12]int{1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12}; x[i] = 0; return x }

//go:noinline
func ret() [12]int { return [12]int{5: 3, 6: 1, 7: 2, 8: 8, 9: 9, 10: 1} }

//go:noinline
func addr(i int) *int { x := []int{1, 2, 3, 4, 5}; return &x[i] }
func main() {
	fmt.Println(look("YYYY"), look("YY"), look("MON"), look("x"))
	fmt.Println(mut(1), mut(2), app(4), app(5))
	esc()[1] = "z"
	fmt.Println(esc(), keep)
	fmt.Println(arr(3), arr(4), ret(), [10]bool{1: true, 3: true, 4: true, 5: true, 9: true})
	p := addr(1)
	*p = 7
	fmt.Println(*p, *addr(1))
	for i := range []int{9, 8, 7} {
		fmt.Print(i)
	}
	fmt.Println(len([]string{"x", "y"}))
}
