package main

import (
	"errors"
	"fmt"
	"runtime"
	"sort"
	"strings"
)

// Functions whose new results can be in the frame of the caller, stores through pointers to objects in the frame, and the
// cases in which this must not happen.

type node struct {
	left, right *node
	name        string
	vals        []*int
}

var sink any
var keep []*node
var collect = runtime.GC // functions that call it directly have everything on the heap

//go:noinline
func use(x ...any) { runtime.KeepAlive(x) }

func recursive(n int) int { // not inlined
	if n == 0 {
		return 0
	}
	return 1 + recursive(n-1)
}

func children(n *node) []*node {
	recursive(1)
	return []*node{n.left, n.right}
}
func leaf(name string, v int) *node {
	recursive(1)
	x := v
	return &node{name: name, vals: []*int{&x, &v}}
}
func pair(a, b string) *node {
	recursive(1)
	return &node{left: leaf(a, 1), right: leaf(b, 2), name: a + b}
}
func tree(d int) *node {
	if d == 0 {
		return leaf("l", d)
	}
	return &node{left: tree(d - 1), right: tree(d - 1), name: fmt.Sprint("n", d)}
}
func (n *node) sum() int {
	if n == nil {
		return 0
	}
	s := 0
	for _, v := range n.vals {
		s += *v
	}
	return s + n.left.sum() + n.right.sum()
}
func conds(n int) (out []string, err error) {
	recursive(1)
	for i := range n {
		out = append(out, strings.Repeat("x", i))
	}
	if n > 3 {
		err = fmt.Errorf("many: %d %w", n, errors.New("base"))
	}
	return
}
func either(n *node, b bool) *node {
	recursive(1)
	if b {
		return n
	}
	return &node{left: n, name: "new"}
}
func maybeKept(b bool) *node {
	recursive(1)
	n := &node{name: "kept?"}
	if b {
		keep = append(keep, n)
	}
	return n
}
func inLoop(n int) *node {
	recursive(1)
	var last *node
	for i := range n {
		last = &node{left: last, name: fmt.Sprint(i)}
	}
	return last
}
func variable(n int) []int {
	recursive(1)
	s := make([]int, n)
	for i := range s {
		s[i] = i
	}
	return s
}
func boxed(i int) any {
	recursive(1)
	return [3]int{i, i + 1, i + 2}
}
func addr(i int) *int {
	recursive(1)
	return &i
}

// Stores through parameters.
func (n *node) set(l *node) *node {
	recursive(1)
	n.left = l
	return n
}
func link(a, b *node) { recursive(1); a.right, b.left = b, a }
func push(s []*node, n *node) []*node {
	recursive(1)
	if len(s) > 0 {
		s[0] = n
	}
	return append(s, n)
}
func deep(a *node, n *node) { recursive(1); a.left.left = n }
func self(p *node, q *node, n int) *node {
	if n == 0 {
		p.left = q
		return nil
	}
	t := &node{}
	self(t, q, n-1)
	p.left = t.left
	return t.left
}
func churn() {
	for range 50 {
		sink = make([]byte, 1000)
	}
	var a [100]uintptr
	for i := range a {
		a[i] = ^uintptr(i)
	}
	use(a)
	collect()
	sink = nil
}

func partOfPair() *node {
	recursive(1)
	p := pair("part", "other") // in our frame, if nothing of it were returned
	return p.left
}
func partKept() string {
	p := pair("kept part", "other")
	keep = append(keep, p.right)
	return p.left.name
}
func getsList() []*node {
	recursive(1)
	a, b := leaf("a", 5), leaf("b", 6)
	return children(&node{left: a, right: b})
}
func localInto() *node {
	var out node
	x := node{name: "x"}
	out.set(&x)
	churn()
	return out.left
}
func outlives() (r []*node) {
	var holder node
	for i := range 3 {
		n := node{name: fmt.Sprint("i", i)}
		holder.set(&n)
		r = append(r, holder.left)
	}
	return
}

func main() {
	churnAll := func(f func()) {
		f()
		churn()
	}
	for range 3 {
		churnAll(func() {
			n := &node{left: leaf("a", 3), right: leaf("b", 4), name: "p"}
			c := children(n)
			churn()
			fmt.Println(len(c), c[0].name, c[1].name, c[0].sum(), c[1].sum())
			p := pair("x", "y")
			churn()
			fmt.Println(p.name, p.left.name, p.right.sum(), p.sum())
			t := tree(4)
			churn()
			fmt.Println(t.name, t.left.right.name, t.sum())
			out, err := conds(5)
			churn()
			fmt.Println(out, err, errors.Unwrap(err))
			e := either(n, false)
			e2 := either(e, true)
			churn()
			fmt.Println(e.left.name, e2.name, e2 == e)
			m := maybeKept(true)
			m2 := maybeKept(false)
			churn()
			fmt.Println(m.name, m2.name, len(keep), keep[len(keep)-1] == m)
			l := inLoop(5)
			churn()
			for ; l != nil; l = l.left {
				fmt.Print(l.name, " ")
			}
			fmt.Println(variable(3), len(variable(100)), boxed(7), *addr(9))
			g := getsList()
			churn()
			fmt.Println(g[0].name, g[1].sum())
			fmt.Println(localInto().name)
			pp := partOfPair()
			churn()
			k := partKept()
			churn()
			fmt.Println(pp.name, pp.sum(), k, keep[len(keep)-1].name, keep[len(keep)-1].sum())
			for _, o := range outlives() {
				fmt.Print(o.name, " ")
			}
			fmt.Println()
		})
		churnAll(func() {
			var a, b node
			a.name, b.name = "A", "B"
			link(&a, &b)
			churn()
			fmt.Println(a.right.name, b.left.name, a.right.left.right.name)
			list := make([]*node, 0, 4)
			for i := range 6 {
				list = push(list, leaf(fmt.Sprint("p", i), i))
			}
			churn()
			s := 0
			for _, x := range list {
				s += x.sum()
			}
			fmt.Println(len(list), list[0].name, s)
			q := &node{left: &node{}}
			deep(q, leaf("deep", 1))
			churn()
			fmt.Println(q.left.left.name)
			x := node{name: "self"}
			y := self(&node{}, &x, 3)
			churn()
			fmt.Println(y.name, y == &x)
			var all []*node
			for i := range 4 {
				v := leaf(fmt.Sprint("v", i), i)
				all = append(all, v)
			}
			churn()
			sort.Slice(all, func(i, j int) bool { return all[i].name > all[j].name })
			for _, v := range all {
				fmt.Print(v.name, v.sum(), " ")
			}
			fmt.Println()
			ch := make(chan *node, 1)
			go func() { ch <- leaf("sent", 8) }()
			r := <-ch
			churn()
			fmt.Println(r.name, r.sum())
			mp := map[string]*node{}
			for i := range 3 {
				mp[fmt.Sprint(i)] = pair("m", fmt.Sprint(i))
			}
			churn()
			fmt.Println(mp["0"].sum(), mp["1"].right.name, mp["2"].name)
		})
	}
	// Enough elements to come back later.
	var rs []*node
	for i := range 100 {
		rs = append(rs, pair("r", fmt.Sprint(i)))
	}
	churn()
	s := 0
	for i, r := range rs {
		s += r.sum()
		if r.right.name != fmt.Sprint(i) {
			fmt.Println("bad", i, r.right.name)
		}
	}
	fmt.Println(s)
}
