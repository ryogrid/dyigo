package main

import (
	"errors"
	"fmt"
	"io"
	"reflect"
	"strings"
)

// Type switches whose concrete cases are searched by the hash of the type.

type A struct{}
type B struct{ n int }
type C []int
type D map[string]int
type E func()
type F *int
type G [2]int
type H chan int
type S string

func (A) String() string { return "A" }
func (*B) String() string { return "B" }

func big(x any) string {
	switch v := x.(type) {
	case A:
		return "A"
	case *B:
		return fmt.Sprint("*B ", v.n)
	case B, C:
		return fmt.Sprint("B or C ", v)
	case D:
		return "D"
	case E:
		return "E"
	case F:
		return "F"
	case G:
		return fmt.Sprint("G ", v[1])
	case H:
		return "H"
	case int, int8, int16, int32, int64:
		return fmt.Sprint("int ", v)
	case uint, uint8, uint16, uint32, uint64:
		return fmt.Sprint("uint ", v)
	case float32, float64:
		return "float"
	case string:
		return "string " + v
	case []byte:
		return "bytes"
	case error:
		return "error " + v.Error()
	case S:
		return "S"
	case fmt.Stringer:
		return "stringer " + v.String()
	case *strings.Builder, *strings.Reader, io.Reader:
		return "io"
	case nil:
		return "nil"
	case bool, complex128, []string, map[int]int, struct{ x int }, [3]byte:
		return fmt.Sprint("other ", v)
	default:
		return "default " + fmt.Sprintf("%T", v)
	}
}

func nonEmpty(x fmt.Stringer) string {
	switch x.(type) {
	case A:
		return "A"
	case *B:
		return "*B"
	case S2:
		return "S2"
	case *S2:
		return "*S2"
	case T5:
		return "T5"
	case nil:
		return "nil"
	}
	return "other"
}

type S2 string

func (S2) String() string  { return "" }
func (*S2) String2() string { return "" }

type T5 int

func (T5) String() string { return "" }

func generic[P any](x any) int {
	switch x.(type) {
	case P:
		return 0
	case string:
		return 1
	case []P:
		return 2
	case []byte:
		return 3
	case int:
		return 4
	case float64:
		return 5
	}
	return 6
}

func two[P, Q any](x any) string {
	switch x.(type) {
	case P, string:
		return "P or string"
	case Q:
		return "Q"
	case int, int8, int16:
		return "int"
	case bool:
		return "bool"
	}
	return "none"
}

func local1(x any) string {
	type L struct{}
	switch x.(type) {
	case L:
		return "local1 L"
	case int, int8, int16, int32, int64:
		return "int"
	}
	return "local1 none"
}
func local2(x any) (any, string) {
	type L struct{}
	switch x.(type) {
	case L:
		return L{}, "local2 L"
	case int, int8, int16, int32, int64:
		return nil, "int"
	}
	return L{}, "local2 none"
}

func seq(yield func(any) bool) {
	for _, v := range []any{1, "s", 2.0, A{}} {
		if !yield(v) {
			return
		}
	}
}

func main() {
	vals := []any{A{}, &B{3}, B{4}, C{1}, D{}, E(nil), F(nil), G{1, 2}, H(nil), 1, int8(2), int64(3), uint(4), uint64(5), 1.5,
		float32(2), "s", []byte("b"), errors.New("e"), S("x"), S2("y"), &strings.Builder{}, strings.NewReader(""), nil, true,
		complex(1, 2), []string{}, map[int]int{}, struct{ x int }{1}, [3]byte{}, [4]byte{}, T5(1), reflect.New(reflect.StructOf([]reflect.StructField{{Name: "X", Type: reflect.TypeOf(0)}})).Elem().Interface()}
	for _, v := range vals {
		fmt.Println(big(v))
	}
	for _, v := range []fmt.Stringer{A{}, &B{}, S2(""), T5(1), nil} {
		fmt.Println(nonEmpty(v))
	}
	fmt.Println(generic[string]("foo"), generic[byte]([]byte{}), generic[int](1), generic[float64](1.0), generic[bool](true), generic[int](2.5))
	fmt.Println(two[int, string](1), two[int, string]("s"), two[bool, int](1), two[string, int8](int8(1)), two[float64, int](true))
	v, s := local2(nil)
	fmt.Println(local1(v), s, local1(1))
	for x := range seq {
		fmt.Println(big(x))
	}
	// Itabs that the runtime makes when an interface is converted to another one.
	for _, v := range []any{A{}, &B{}, S2(""), T5(1)} {
		if s, ok := v.(fmt.Stringer); ok {
			fmt.Println(nonEmpty(s))
		}
	}
	inl := func(x any) string { return big(x) }
	fmt.Println(inl(T5(2)), inl(int16(3)))
}
