package main

type S struct {
	a int8
	b float64
	c [3]uint16
	_ int
	d string
}
type E1 struct{ x, y int }
type Wrap struct {
	*E1
	S
}

func (e *E1) Sum() int { return e.x + e.y }

func conv(f float64) {
	println(int8(f), int32(f), int64(f), uint8(f), uint32(f), uint64(f), float32(f))
}

type Stack []int

func (s *Stack) Push(v int) { *s = append(*s, v) }
func (s *Stack) Pop() int {
	old := *s
	v := old[len(old)-1]
	*s = old[:len(old)-1]
	return v
}

func multi() (int, string, error) { return 1, "x", nil }

type MyErr int

func (e MyErr) Error() string { return "myerr" }

func fails(n int) error {
	if n > 0 {
		return MyErr(n)
	}
	return nil
}

func main() {
	for _, f := range []float64{0, 1.5, -1.5, 300.7, 3e9, -3e9, 1e19, 1e300} {
		conv(f)
	}
	for _, f := range []float64{0.1, 1e6, 123456, 1234567, 1e-5, 0.0001, 1e21, 1.0 / 3, 5e-324} {
		println(f, float32(f), -f)
	}
	zero := 0.0
	println(1/zero, -1/zero, zero/zero, zero == -zero)
	x, y := int64(-1<<63), int64(-1)
	println(x/y, x%y, -x, x*y, uint64(x)>>63, x>>70, uint8(y)+100)
	s := S{a: -1, b: 2, d: "d"}
	t := s
	println(s == t)
	t.c[2]++
	println(s == t, t.c[2])
	w := Wrap{&E1{3, 4}, s}
	w.x = 10
	println(w.Sum(), w.a, w.E1.y)
	m := map[S]int{s: 1, t: 2}
	println(m[s], m[t], len(m))
	im := map[any]string{1: "int", "a": "string", 2.5: "float", E1{1, 2}: "struct"}
	println(im[1], im["a"], im[2.5], im[E1{1, 2}], im[int8(1)] == "")
	var st Stack
	for i := range 5 {
		st.Push(i * i)
	}
	println(st.Pop(), st.Pop(), len(st), cap(st))
	a, b, e := multi()
	println(a, b, e == nil, fails(0) == nil, fails(1).Error(), fails(2) == MyErr(2))
	switch {
	case a > 0:
		println("one")
		fallthrough
	case a > 5:
		println("two")
	default:
		println("three")
	}
	arr := [...]string{2: "c", 0: "a"}
	println(len(arr), arr[0]+arr[1]+arr[2])
	p := &arr
	for i, v := range p {
		print(i, v, ";")
	}
	println()
	caps := make([]int, 4) // gc starts non-escaping slices with a stack buffer
	last := -1
	for i := 0; i < 3000; i++ {
		caps = append(caps, i)
		if cap(caps) != last {
			last = cap(caps)
			print(last, " ")
		}
	}
	println()
	i := 0
loop:
	if i < 3 {
		i++
		goto loop
	}
	println(i, 7&^5, ^3, 1<<3|1, "é"[0], len("世界"))
	const big = 1 << 100
	println(big>>98, float32(big))
	defer func() {
		println(recover().(MyErr))
		var e error = MyErr(3)
		panic(e)
	}()
	panic(MyErr(1))
}
