package main

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"iter"
	"maps"
	"os"
	"os/exec"
	"os/signal"
	"reflect"
	"runtime"
	"runtime/debug"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
	"unique"
	"weak"
)

type node struct {
	next *node
	v    [4]int
}

func count(n int) iter.Seq[int] {
	return func(yield func(int) bool) {
		defer fmt.Println("count ends")
		for i := range n {
			if !yield(i) {
				return
			}
		}
	}
}

func coroutines() {
	next, stop := iter.Pull(count(3))
	for v, ok := next(); ok; v, ok = next() {
		fmt.Println("pull", v)
	}
	stop()
	next, stop = iter.Pull(count(3))
	fmt.Println(next())
	stop()
	fmt.Println(next())
	next, _ = iter.Pull(func(yield func(int) bool) { panic("in iterator") })
	func() {
		defer func() { fmt.Println("recovered", recover()) }()
		next()
	}()
}

// waitGC collects until the condition holds.
func waitGC(cond func() bool) bool {
	for range 200 {
		runtime.GC()
		if cond() {
			return true
		}
		time.Sleep(time.Millisecond)
	}
	return false
}

//go:noinline
func garbage(finalized, cleaned *atomic.Int32) []weak.Pointer[node] {
	var w []weak.Pointer[node]
	for i := range 100 {
		a, b := &node{}, &node{}
		a.next = b
		b.v[0] = i
		// b is reachable from a, so it can only be finalized later.
		runtime.SetFinalizer(a, func(a *node) {
			if a.next.v[0] >= 0 {
				finalized.Add(1)
			}
		})
		runtime.SetFinalizer(b, func(b *node) { b.v[0] = -1; finalized.Add(1) })
		c := new(node)
		runtime.AddCleanup(c, func(n int) { cleaned.Add(int32(n)) }, 2)
		w = append(w, weak.Make(c))
	}
	return w
}

func collector() {
	var finalized, cleaned atomic.Int32
	w := garbage(&finalized, &cleaned)
	fmt.Println("finalized", waitGC(func() bool { return finalized.Load() >= 190 }))
	fmt.Println("cleaned", waitGC(func() bool { return cleaned.Load() >= 190 }))
	dead := 0
	for _, p := range w {
		if p.Value() == nil {
			dead++
		}
	}
	fmt.Println("weak", dead >= 95)
	keep := &node{}
	wk := weak.Make(keep)
	runtime.GC()
	fmt.Println("strong", wk.Value() == keep, wk == weak.Make(keep))
	runtime.KeepAlive(keep)
	h := unique.Make("a" + strconv.Itoa(1))
	fmt.Println(h == unique.Make("a1"), h == unique.Make("b"), h.Value())
	var before, after runtime.MemStats
	runtime.ReadMemStats(&before)
	x := make([][]byte, 1000)
	for i := range x {
		x[i] = make([]byte, 1000)
	}
	runtime.ReadMemStats(&after)
	fmt.Println(after.Mallocs-before.Mallocs >= 1000, after.TotalAlloc-before.TotalAlloc >= 1000*1000, after.NumGC > 0)
	fmt.Println(debug.SetGCPercent(50), debug.SetGCPercent(100))
	p := sync.Pool{New: func() any { return 7 }}
	fmt.Println(p.Get())
}

func timers() {
	start := time.Now()
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Millisecond)
	defer cancel()
	<-ctx.Done()
	fmt.Println(ctx.Err(), time.Since(start) >= 20*time.Millisecond)

	t := time.NewTimer(time.Millisecond)
	time.Sleep(5 * time.Millisecond)
	fmt.Println(len(t.C), cap(t.C), t.Stop())
	select {
	case <-t.C:
		fmt.Println("stale value")
	default:
		fmt.Println("nothing")
	}
	fmt.Println(t.Reset(time.Millisecond))
	<-t.C
	tick := time.NewTicker(2 * time.Millisecond)
	for range 3 {
		<-tick.C
	}
	tick.Reset(time.Hour)
	select {
	case <-tick.C:
		fmt.Println("stale tick")
	case <-time.After(5 * time.Millisecond):
	}
	var n atomic.Int32
	f := time.AfterFunc(time.Hour, func() { n.Add(1) })
	fmt.Println(f.Stop(), f.Stop(), f.Reset(0))
	time.Sleep(5 * time.Millisecond)
	fmt.Println(n.Load())
}

func synchronisation() {
	var mu sync.RWMutex
	cond := sync.NewCond(&sync.Mutex{})
	var wg sync.WaitGroup
	total, ready := 0, 0
	for i := range 20 {
		wg.Go(func() {
			cond.L.Lock()
			ready++
			cond.Broadcast()
			for ready < 20 {
				cond.Wait()
			}
			cond.L.Unlock()
			for range 500 {
				if i%4 == 0 {
					mu.Lock()
					total++
					mu.Unlock()
				} else {
					mu.RLock()
					_ = total
					mu.RUnlock()
				}
			}
		})
	}
	wg.Wait()
	fmt.Println(total, ready)
	var once sync.Once
	for range 3 {
		once.Do(func() { fmt.Println("once") })
	}
	var m sync.Map
	for i := range 10 {
		m.Store(i, i*i)
	}
	v, ok := m.Load(7)
	_, no := m.Load(11)
	fmt.Println(v, ok, no)
}

func system() {
	c := make(chan os.Signal, 1)
	signal.Notify(c, syscall.SIGUSR1)
	syscall.Kill(os.Getpid(), syscall.SIGUSR1)
	fmt.Println(<-c)
	signal.Stop(c)
	out, err := exec.Command("sh", "-c", "echo out; exit 3").Output()
	var ee *exec.ExitError
	fmt.Printf("%q %v %v\n", out, errors.As(err, &ee), err)
	cmd := exec.Command("cat")
	cmd.Stdin = strings.NewReader("through a pipe")
	var b bytes.Buffer
	cmd.Stdout = &b
	fmt.Println(cmd.Run(), b.String())
	dir, _ := os.MkdirTemp("", "services")
	defer os.RemoveAll(dir)
	fmt.Println(os.WriteFile(dir+"/f", []byte("data"), 0o600))
	d, err := os.ReadFile(dir + "/f")
	fmt.Println(string(d), err)
	_, err = os.Open(dir + "/missing")
	fmt.Println(errors.Is(err, os.ErrNotExist))
	os.Setenv("SERVICES", "x")
	fmt.Println(os.Getenv("SERVICES"), os.ExpandEnv("$SERVICES-y"))
}

type shape interface{ area() int }
type square struct {
	Side int `unit:"cm"`
	tag  string
}

func (s square) area() int      { return s.Side * s.Side }
func (s *square) Grow(by int)   { s.Side += by }
func (s square) String() string { return "square " + strconv.Itoa(s.Side) }

func reflection() {
	s := &square{3, "t"}
	v := reflect.ValueOf(s).Elem()
	t := v.Type()
	fmt.Println(t, t.Kind(), t.NumField(), t.Field(0).Tag.Get("unit"), t.Field(1).PkgPath)
	v.Field(0).SetInt(5)
	fmt.Println(s, v.CanAddr(), v.Field(1).CanSet(), t.NumMethod(), reflect.PointerTo(t).NumMethod())
	fmt.Println(t.Implements(reflect.TypeFor[fmt.Stringer]()), t.Implements(reflect.TypeFor[shape]()), t.AssignableTo(reflect.TypeFor[any]()))
	m := reflect.MakeMap(reflect.MapOf(reflect.TypeFor[string](), reflect.TypeFor[[2]float64]()))
	m.SetMapIndex(reflect.ValueOf("k"), reflect.ValueOf([2]float64{1, 2}))
	fmt.Println(m.Interface(), m.Len(), m.Type())
	st := reflect.StructOf([]reflect.StructField{{Name: "A", Type: reflect.TypeFor[int](), Tag: `json:"a"`}, {Name: "B", Type: reflect.TypeFor[[]string]()}})
	sv := reflect.New(st).Elem()
	sv.Field(0).SetInt(4)
	sv.Field(1).Set(reflect.Append(sv.Field(1), reflect.ValueOf("x")))
	fmt.Printf("%+v %v\n", sv.Interface(), st)
	a := reflect.New(reflect.ArrayOf(3, reflect.TypeFor[square]())).Elem()
	b := reflect.New(reflect.ArrayOf(3, reflect.TypeFor[square]())).Elem()
	fmt.Println(a.Interface() == b.Interface(), reflect.DeepEqual(map[int][]int{1: {2}}, map[int][]int{1: {2}}))
	ch := reflect.MakeChan(reflect.ChanOf(reflect.BothDir, reflect.TypeFor[int]()), 1)
	ch.Send(reflect.ValueOf(8))
	i, r, ok := reflect.Select([]reflect.SelectCase{{Dir: reflect.SelectRecv, Chan: ch}, {Dir: reflect.SelectRecv, Chan: reflect.ValueOf(make(chan int))}})
	fmt.Println(i, r, ok)
	i, _, _ = reflect.Select([]reflect.SelectCase{{Dir: reflect.SelectRecv, Chan: ch}, {Dir: reflect.SelectDefault}})
	fmt.Println(i)
	x := reflect.ValueOf(&[]int{3, 1, 2}).Elem()
	reflect.Swapper(x.Interface())(0, 1)
	x.Set(reflect.AppendSlice(x, x.Slice(1, 2)))
	fmt.Println(x, x.Cap() >= 4)
	func() {
		defer func() { fmt.Println(recover() != nil) }()
		reflect.ValueOf(3).SetInt(4)
	}()
}

func main() {
	coroutines()
	collector()
	timers()
	synchronisation()
	system()
	reflection()
	fmt.Println(slices.Sorted(maps.Keys(map[string]int{"z": 1, "y": 2})), runtime.Version(), runtime.GOOS, runtime.NumGoroutine() > 0)
	defer fmt.Println("deferred")
	go func() {
		defer fmt.Println("goexit")
		runtime.Goexit()
	}()
	time.Sleep(5 * time.Millisecond)
	os.Exit(3)
}
