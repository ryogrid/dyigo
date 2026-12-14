package main

func count(n int) func(func(int) bool) {
	return func(yield func(int) bool) {
		defer println("iterator done", n)
		for i := 0; i < n; i++ {
			if !yield(i) {
				return
			}
		}
	}
}

func find(n, want int) (r string) {
	defer func() { r += "!" }()
	for i := range count(n) {
		if i == want {
			return "found"
		}
	}
	return "none"
}

func nested() int {
	t := 0
outer:
	for i := range count(5) {
		for j := range count(5) {
			switch {
			case j == 3:
				continue outer
			case i == 2:
				break outer
			case i == 1 && j == 1:
				break
			default:
				t += 10*i + j
			}
		}
	}
	return t
}

func jump() string {
	for i := range count(3) {
		if i == 1 {
			goto out
		}
	}
	return "end"
out:
	return "jumped"
}

func defers() {
	for i := range count(3) {
		defer println("deferred", i)
	}
	println("loop over")
}

func bad(yield func(int) bool) {
	yield(1)
	yield(2)
}

func try(f func()) {
	defer func() {
		if e, ok := recover().(error); ok {
			println(e.Error())
		}
	}()
	f()
}

func swallow(yield func(int) bool) {
	defer func() { recover() }()
	yield(1)
}

func pairs(yield func(string, int) bool) {
	_ = yield("a", 1) && yield("b", 2) && yield("c", 3)
}

func main() {
	println(find(5, 2), find(2, 7))
	println(nested())
	println(jump())
	defers()
	try(func() {
		for range bad {
			break
		}
	})
	try(func() {
		for range swallow {
			panic("x")
		}
	})
	var fs []func() int
	for k, v := range pairs {
		if v == 2 {
			continue
		}
		fs = append(fs, func() int { v++; return v + len(k) })
	}
	for _, f := range fs {
		println(f(), f())
	}
	for range func(yield func() bool) { yield() } {
		println("no values")
	}
}
