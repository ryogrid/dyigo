package main

import (
	"fmt"
	"os"
	"reflect"
	"strconv"
	"strings"
	"unicode"
	"unsafe"
)

// Globals that nothing writes are constants; those written in any way must stay writable.

var names = []string{"zero", "one", "two"}
var limit = 3
var hex = "0123456789abcdef"
var table = [4]int{1, 2, 3, 4}
var elems = []int{1, 2, 3}  // the header is constant, the array is not
var bytes = []byte("hello") // the same
var initd = fmt.Sprint("x") // written by init
var target = 5
var ptr = &target // written through
var flags = struct{ a, b bool }{true, false}
var arr = [3]int{7, 8, 9}
var viaSlice = [3]int{1, 1, 1}
var viaUnsafe = 10
var viaReflect = [2]string{"a", "b"}
var anyVal any = 42
var fn = strings.ToUpper

type T struct{ n int }

func (t *T) inc() { t.n++ }

var meth T

type pair struct {
	k string
	v int
}

var pairs = [...]pair{{"a", 1}, {"b", 2}}

//go:noinline
func name(i int) string {
	if i < limit {
		return names[i]
	}
	return string(hex[i%len(hex)])
}

func main() {
	elems[1] = 20
	copy(bytes, "J")
	*ptr = 6
	meth.inc()
	flags2 := flags
	flags2.b = true
	s := viaSlice[:]
	s[0] = 5
	*(*int)(unsafe.Pointer(&viaUnsafe)) = 11
	reflect.ValueOf(&viaReflect).Elem().Index(1).SetString("B")
	fmt.Println(name(1), name(11), table[2], elems, string(bytes), initd, target, meth.n, strconv.Itoa(len(names)), unicode.IsUpper('A'))
	fmt.Println(flags, flags2, arr[len(os.Args)%3], viaSlice, viaUnsafe, viaReflect, anyVal, fn("up"), pairs[1].k, len(pairs))
}
