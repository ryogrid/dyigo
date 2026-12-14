// Tests write barriers: while collections run all the time, objects move between holders on the heap through
// each way that a program has to store pointers. An object whose only reference moves behind the back of the
// collector is freed, which the marks in it tell (best with GODEBUG=clobberfree=1). Run with
// DYIGO_GCSTRESS=1 and GODEBUG=gccheckmark=1,clobberfree=1, see tests/gc/run.sh.
package main

import (
	"fmt"
	"iter"
	"maps"
	"os"
	"reflect"
	"runtime"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"
	"unsafe"
	"weak"
)

const magic = 0x5ca1ab1e

type obj struct {
	magic uintptr
	id    int
	next  *obj // so that it is not in a span without pointers
	end   uintptr
}

func newObj(id int) *obj { return &obj{magic, id, nil, ^uintptr(id)} }

func check(o *obj) {
	if o == nil || o.magic != magic || o.end != ^uintptr(o.id) {
		fmt.Println("corrupt object", current, o)
		if o != nil {
			fmt.Printf("%+v\n", *o)
		}
		os.Exit(1)
	}
}

// A holder contains one object. take removes it.
type holder interface {
	put(*obj)
	take() *obj
}

type plain struct{ p *obj }

func (h *plain) put(o *obj) { h.p = o }
func (h *plain) take() *obj { o := h.p; h.p = nil; return o }

type pair struct {
	n    int
	a, b *obj
}
type structs struct{ v pair }

func (h *structs) put(o *obj) { h.v = pair{1, nil, o} }
func (h *structs) take() *obj { v := h.v; h.v = pair{}; return v.b }

type bigStruct struct {
	x [10]int
	p [20]*obj
	s string
}
type big struct{ v bigStruct }

func (h *big) put(o *obj) { v := bigStruct{s: "x"}; v.p[o.id%20] = o; h.v = v }
func (h *big) take() *obj {
	v := h.v
	h.v = bigStruct{}
	for _, o := range v.p {
		if o != nil {
			return o
		}
	}
	return nil
}

type arrays struct{ v [8]*obj }

func (h *arrays) put(o *obj) { h.v[o.id&7] = o }
func (h *arrays) take() *obj {
	for i := range h.v {
		if o := h.v[i]; o != nil {
			h.v[i] = nil
			return o
		}
	}
	return nil
}

type copies struct{ v []*obj }

func (h *copies) put(o *obj) {
	t := make([]*obj, 4)
	t[1] = o
	if h.v == nil {
		h.v = make([]*obj, 4)
	}
	copy(h.v, t)
}
func (h *copies) take() *obj { o := h.v[1]; copy(h.v, make([]*obj, 4)); return o }

type shifts struct{ v []*obj }

func (h *shifts) put(o *obj) {
	if h.v == nil {
		h.v = make([]*obj, 9)
	}
	h.v[0] = o
	for i := range 8 {
		copy(h.v[i+1:], h.v[i:i+1])
		copy(h.v[i:], h.v[8:])
		if i < 7 {
			h.v[8] = nil
		}
	}
	h.v[8] = o
}
func (h *shifts) take() *obj { o := h.v[8]; clear(h.v); return o }

type appends struct{ v []*obj }

func (h *appends) put(o *obj) { h.v = append(h.v[:0], o) }
func (h *appends) take() *obj {
	o := h.v[0]
	h.v[0] = nil
	if o.id%16 == 0 {
		h.v = nil
	}
	return o
}

type spreads struct{ v []pair }

func (h *spreads) put(o *obj) { t := []pair{{}, {b: o}}; h.v = append(h.v[:0], t...) }
func (h *spreads) take() *obj { o := h.v[1].b; h.v = slices.Delete(h.v, 0, 2); return o }

type inserts struct{ v []*obj }

func (h *inserts) put(o *obj) { h.v = slices.Insert(h.v, len(h.v)/2, o) }
func (h *inserts) take() *obj { o := h.v[0]; h.v = slices.Delete(h.v, 0, 1); return o }

type strs struct{ s string }

func (h *strs) put(o *obj) { h.s = unsafe.String((*byte)(unsafe.Pointer(o)), unsafe.Sizeof(*o)) }
func (h *strs) take() *obj { s := h.s; h.s = ""; return (*obj)(unsafe.Pointer(unsafe.StringData(s))) }

type ifaces struct{ v any }

func (h *ifaces) put(o *obj) { h.v = o }
func (h *ifaces) take() *obj { v := h.v; h.v = nil; return v.(*obj) }

type boxed struct{ v any }

func (h *boxed) put(o *obj) { h.v = pair{3, o, nil} }
func (h *boxed) take() *obj { v := h.v; h.v = 1; return v.(pair).a }

type closures struct{ f func() *obj }

func (h *closures) put(o *obj) { h.f = func() *obj { return o } }
func (h *closures) take() *obj { f := h.f; h.f = nil; return f() }

// The captured variable is on the heap.
type captured struct {
	set func(*obj)
	get func() *obj
}

func (h *captured) put(o *obj) {
	if h.set == nil {
		var v *obj
		h.set = func(o *obj) { v = o }
		h.get = func() *obj { o := v; v = nil; return o }
	}
	h.set(o)
}
func (h *captured) take() *obj { return h.get() }

type intMap struct{ m map[int]*obj }

func (h *intMap) put(o *obj) {
	if h.m == nil || o.id%10 == 0 {
		h.m = map[int]*obj{}
	}
	h.m[o.id] = o
}
func (h *intMap) take() *obj {
	for k, v := range h.m {
		delete(h.m, k)
		return v
	}
	return nil
}

type strMap struct{ m map[string]pair }

func (h *strMap) put(o *obj) {
	if h.m == nil {
		h.m = make(map[string]pair, 20)
	}
	h.m[fmt.Sprint(o.id%100)] = pair{b: o}
}
func (h *strMap) take() *obj {
	for _, v := range h.m {
		clear(h.m)
		return v.b
	}
	return nil
}

type ptrMap struct{ m map[*obj]bool }

func (h *ptrMap) put(o *obj) {
	if h.m == nil {
		h.m = map[*obj]bool{}
	}
	h.m[o] = true
	if o.id%5 == 0 {
		h.m = maps.Clone(h.m)
	}
}
func (h *ptrMap) take() *obj {
	for k := range h.m {
		delete(h.m, k)
		return k
	}
	return nil
}

type anyMap struct{ m map[any]any }

func (h *anyMap) put(o *obj) {
	if h.m == nil {
		h.m = map[any]any{}
		for i := range 20 {
			h.m[i] = i // a table, not a single group
		}
	}
	h.m["k"] = o
}
func (h *anyMap) take() *obj { o := h.m["k"].(*obj); delete(h.m, "k"); return o }

type chans struct{ c chan *obj }

func (h *chans) put(o *obj) {
	if h.c == nil {
		h.c = make(chan *obj, 3)
	}
	h.c <- o
}
func (h *chans) take() *obj { return <-h.c }

type selects struct{ c chan pair }

func (h *selects) put(o *obj) {
	if h.c == nil {
		h.c = make(chan pair, 1)
	}
	var none chan int
	select {
	case h.c <- pair{b: o}:
	case <-none:
	}
}
func (h *selects) take() *obj {
	var none chan int
	select {
	case p := <-h.c:
		return p.b
	case <-none:
	}
	return nil
}

type atomics struct{ p atomic.Pointer[obj] }

func (h *atomics) put(o *obj) {
	if o.id&1 == 0 {
		h.p.Store(o)
	} else if !h.p.CompareAndSwap(nil, o) {
		panic("CompareAndSwap")
	}
}
func (h *atomics) take() *obj {
	if o := h.p.Load(); o.id&1 == 0 {
		return h.p.Swap(nil)
	} else {
		h.p.Store(nil)
		return o
	}
}

type atomicFuncs struct{ p unsafe.Pointer }

func (h *atomicFuncs) put(o *obj) { atomic.StorePointer(&h.p, unsafe.Pointer(o)) }
func (h *atomicFuncs) take() *obj { return (*obj)(atomic.SwapPointer(&h.p, nil)) }

type values struct{ v atomic.Value }

func (h *values) put(o *obj) { h.v.Store(o) }
func (h *values) take() *obj { return h.v.Swap((*obj)(nil)).(*obj) }

type reflects struct {
	V pair
	P *obj
	S []*obj
}

func (h *reflects) put(o *obj) {
	v := reflect.ValueOf(h).Elem()
	switch o.id % 3 {
	case 0:
		v.Field(1).Set(reflect.ValueOf(o))
	case 1:
		v.Field(0).Set(reflect.ValueOf(pair{a: o}))
	case 2:
		v.Field(2).Set(reflect.Append(v.Field(2), reflect.ValueOf(o)))
	}
}
func (h *reflects) take() *obj {
	v := reflect.ValueOf(h).Elem()
	if o := h.P; o != nil {
		v.Field(1).SetZero()
		return o
	}
	if o := h.V.a; o != nil {
		v.Field(0).Set(reflect.Zero(v.Field(0).Type()))
		return o
	}
	o := v.Field(2).Index(0).Interface().(*obj)
	v.Field(2).Index(0).Set(reflect.Zero(reflect.TypeFor[*obj]()))
	v.Field(2).SetLen(0)
	return o
}

// Arguments and results pass through frames made by reflect.
type calls struct{ p *obj }

func (h *calls) swap(o *obj) (*obj, int) { old := h.p; h.p = o; return old, 1 }
func (h *calls) put(o *obj) {
	reflect.ValueOf(h.swap).Call([]reflect.Value{reflect.ValueOf(o)})
}
func (h *calls) take() *obj {
	f := reflect.MakeFunc(reflect.TypeFor[func() *obj](), func([]reflect.Value) []reflect.Value {
		return reflect.ValueOf(h).MethodByName("Swap2").Call(nil)
	})
	return f.Interface().(func() *obj)()
}
func (h *calls) Swap2() *obj { o := h.p; h.p = nil; return o }

type pools struct{ p sync.Pool }

func (h *pools) put(o *obj) { h.p.Put(&pair{b: o}) }
func (h *pools) take() *obj {
	// A collection may have emptied the pool.
	if p := h.p.Get(); p != nil {
		return p.(*pair).b
	}
	return newObj(int(lost.Add(1)))
}

var lost atomic.Int64

var globals [64]*obj
var globalIndex atomic.Int32

type global struct{ i int32 }

func (h *global) put(o *obj) {
	if h.i == 0 {
		h.i = globalIndex.Add(1)
	}
	globals[h.i%64] = o
}
func (h *global) take() *obj { o := globals[h.i%64]; globals[h.i%64] = nil; return o }

type defers struct{ p *obj }

func (h *defers) put(o *obj) { defer func(o *obj) { h.p = o }(o) }
func (h *defers) take() (o *obj) {
	defer func() { recover(); h.p = nil }()
	o = h.p
	panic(o)
}

// Deferred calls in a loop have records on the heap, which alone refer to the closures.
type loopDefers struct{ p *obj }

func (h *loopDefers) put(o *obj) {
	for i := range 100 {
		x := newObj(i)
		defer func() {
			check(x)
			if i == 50 {
				h.p = o
			}
		}()
		garbage(i)
	}
}
func (h *loopDefers) take() *obj { o := h.p; h.p = nil; return o }

type goroutines struct{ p *obj }

func (h *goroutines) put(o *obj) {
	c := make(chan bool)
	go func() { h.p = o; c <- true }()
	<-c
}
func (h *goroutines) take() *obj {
	c := make(chan *obj)
	go func(o *obj) { runtime.Gosched(); c <- o }(h.p)
	h.p = nil
	return <-c
}

type swaps struct{ a, b *obj }

func (h *swaps) put(o *obj) { h.a = o; h.a, h.b = h.b, h.a; h.a, h.b = h.b, h.a }
func (h *swaps) take() *obj { var o *obj; o, h.a = h.a, nil; return o }

type pulls struct {
	next func() (*obj, bool)
	in   *obj
}

func (h *pulls) put(o *obj) {
	if h.next == nil {
		h.next, _ = iter.Pull(func(yield func(*obj) bool) {
			for {
				o := h.in
				h.in = nil
				if !yield(o) {
					return
				}
			}
		})
	}
	h.in = o
}
func (h *pulls) take() *obj { o, _ := h.next(); return o }

type weaks struct {
	w weak.Pointer[obj]
	p *obj
}

func (h *weaks) put(o *obj) { h.w = weak.Make(o); h.p = o }
func (h *weaks) take() *obj {
	// Strong again while the only strong reference goes away.
	o := h.w.Value()
	h.p = nil
	return o
}

type timers struct {
	c chan *obj
}

func (h *timers) put(o *obj) {
	if h.c == nil {
		h.c = make(chan *obj, 1)
	}
	time.AfterFunc(0, func() { h.c <- o })
}
func (h *timers) take() *obj { return <-h.c }

type generic[T any] struct{ v struct{ a, b T } }

func (h *generic[T]) set(v T)  { h.v.b = v }
func (h *generic[T]) get() T   { v := h.v; clear(unsafe.Slice(&h.v, 1)); return v.b }

type generics struct{ g generic[*obj] }

func (h *generics) put(o *obj) { h.g.set(o) }
func (h *generics) take() *obj { return h.g.get() }

var current string

func kind[T any, P interface {
	*T
	holder
}](name string) func() (string, holder) {
	return func() (string, holder) { return name, P(new(T)) }
}

var kinds = []func() (string, holder){
	kind[plain]("plain"), kind[structs]("structs"), kind[big]("big"), kind[arrays]("arrays"), kind[copies]("copies"),
	kind[shifts]("shifts"), kind[appends]("appends"), kind[spreads]("spreads"), kind[inserts]("inserts"), kind[strs]("strs"),
	kind[ifaces]("ifaces"), kind[boxed]("boxed"), kind[closures]("closures"), kind[captured]("captured"), kind[intMap]("intMap"),
	kind[strMap]("strMap"), kind[ptrMap]("ptrMap"), kind[anyMap]("anyMap"), kind[chans]("chans"), kind[selects]("selects"),
	kind[atomics]("atomics"), kind[atomicFuncs]("atomicFuncs"), kind[values]("values"), kind[reflects]("reflects"), kind[calls]("calls"),
	kind[pools]("pools"), kind[global]("global"), kind[defers]("defers"), kind[loopDefers]("loopDefers"), kind[goroutines]("goroutines"), kind[swaps]("swaps"),
	kind[pulls]("pulls"), kind[weaks]("weaks"), kind[timers]("timers"), kind[generics]("generics"),
}

// run moves objects between holders of one kind, for some time.
func run(mk func() (string, holder), d time.Duration) {
	name, _ := mk()
	current = name
	const workers, n = 4, 64
	var wg sync.WaitGroup
	start := time.Now()
	var moves atomic.Int64
	for w := range workers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			hs := make([]holder, n)
			if name == "global" {
				hs = hs[:n/workers]
			}
			for i := range hs {
				_, hs[i] = mk()
				hs[i].put(newObj(w*n + i))
			}
			x := uint32(w + 1)
			m := 0
			for ; m%64 != 0 || time.Since(start) < d; m++ {
				x ^= x << 13
				x ^= x >> 17
				x ^= x << 5
				i, j := int(x>>8)%len(hs), int(x>>20)%len(hs)
				if i == j {
					continue
				}
				a := hs[i].take()
				check(a)
				b := hs[j].take()
				hs[j].put(a)
				check(b)
				hs[i].put(b)
				if m%8 == 0 {
					garbage(m)
				}
			}
			moves.Add(int64(m))
			for _, h := range hs {
				check(h.take())
			}
		}()
	}
	wg.Wait()
	if testing := os.Getenv("VERBOSE") != ""; testing {
		var ms runtime.MemStats
		runtime.ReadMemStats(&ms)
		fmt.Println(name, moves.Load(), "moves, collections:", ms.NumGC)
	}
}

var sink any

// garbage makes the collector reuse memory of the size of objects.
func garbage(n int) {
	var last *obj
	for range 4 {
		last = &obj{next: last}
	}
	sink = last
}

func main() {
	d := 50 * time.Millisecond
	if s := os.Getenv("DURATION"); s != "" {
		d, _ = time.ParseDuration(s)
	}
	only := strings.Join(os.Args[1:], " ")
	for _, k := range kinds {
		if name, _ := k(); only == "" || strings.Contains(only, name) {
			run(k, d)
		}
	}
	fmt.Println("ok")
}
