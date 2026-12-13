package main

type node struct {
	l, r *node
	v    [3]int
}

func build(d int) *node {
	if d == 0 {
		return &node{}
	}
	return &node{build(d - 1), build(d - 1), [3]int{d, d, d}}
}
func (n *node) count() int {
	if n == nil {
		return 0
	}
	return 1 + n.l.count() + n.r.count()
}

func gen(n int) <-chan int {
	c := make(chan int)
	go func() {
		defer close(c)
		for i := 2; i < n; i++ {
			c <- i
		}
	}()
	return c
}

func filter(in <-chan int, p int) <-chan int {
	out := make(chan int)
	go func() {
		for v := range in {
			if v%p != 0 {
				out <- v
			}
		}
		close(out)
	}()
	return out
}

func main() {
	c := gen(120)
	sum := 0
	for {
		p, ok := <-c
		if !ok {
			break
		}
		sum += p
		c = filter(c, p)
	}
	println("primes", sum)

	// Allocation from many goroutines at once, with live data across collections.
	keep := build(12)
	done := make(chan int, 4)
	for g := 0; g < 8; g++ {
		go func() {
			t := 0
			for i := 0; i < 30; i++ {
				t += build(9).count()
			}
			done <- t
		}()
	}
	total := 0
	for range 8 {
		total += <-done
	}
	println(total, keep.count())

	a, b, quit := make(chan int), make(chan string), make(chan bool)
	go func() {
		for i := 0; i < 100; i++ {
			a <- i
		}
		quit <- true
	}()
	go func() {
		for i := 0; i < 50; i++ {
			b <- "xy"
		}
		quit <- true
	}()
	n, m := 0, 0
	for q := 0; q < 2; {
		select {
		case v := <-a:
			n += v
		case s := <-b:
			m += len(s)
		case <-quit:
			q++
		}
	}
	println(n, m)
	select {
	case v := <-a:
		println(v)
	default:
		println("default")
	}
	mm := map[int]string{}
	for i := 0; i < 5000; i++ {
		mm[i*7] = string(rune('a' + i%26))
	}
	for i := 0; i < 5000; i += 2 {
		delete(mm, i*7)
	}
	println(len(mm), mm[7], mm[14] == "")
	var never chan int
	<-never
}
