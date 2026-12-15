package main

import "fmt"

// Switches over constant strings, searched by length and words.

type Name string

const named = "constant name"

func many(s string) int {
	switch s {
	case "":
		return 0
	case "a", "b":
		return 1
	case "abc", "abd", "xyz":
		return 3
	case "abcde", "abcdf":
		return 5
	case "abcdef":
		return 6
	case "abcdefg", "\x80\xff\xfe\x01\x02\x03\x04":
		return 7
	case "abcdefgh", "\xff\xff\xff\xff\xff\xff\xff\xff":
		return 8
	case "abcdefghi", "abcdefghj", "bbcdefghi":
		return 9
	case "abcdefghijklmnop", "abcdefghijklmnoq":
		return 16
	case "abcdefghijklmnopq", "abcdefghijklmnopr", "abcdefgh-ijklmnopq":
		return 17
	case "a long string that shares its beginning 1", "a long string that shares its beginning 2", "a long string that shares its beginning 3":
		return 40
	case named:
		return 13
	case "1", "2", "3", "4", "5", "6", "7", "8", "9", "c", "d", "e":
		return 100
	}
	return -1
}

func tagless(s, t string) string {
	switch {
	case s == "x":
		return "x1"
	case s == "x":
		return "x2"
	case s == "y":
		return "y"
	case t == "x":
		return "t x"
	case s == "z", s == "w":
		return "zw"
	case s == "v":
		return "v"
	case s == "u":
		return "u"
	case s == "q":
		return "q"
	}
	return "none"
}

func mixed(s string, dyn string) string {
	switch s {
	case "a", "b", "c", "d", "e", "f":
		return "first"
	case dyn:
		return "dynamic"
	case "g", "h", "i", "j", "k", "l", "m":
		return "second"
	}
	return "none"
}

func flow(s string) (r string) {
outer:
	for i := range 2 {
		switch s {
		case "one", "two", "three", "four", "five":
			r += "a"
			fallthrough
		case "six", "seven":
			r += "b"
			if i == 1 {
				break outer
			}
		case "eight", "nine", "ten":
			r += "c"
			break outer
		default:
			r += "d"
		}
	}
	return
}

func iface(x any) string {
	switch x {
	case "a", "b", "c", "d", "e", "f", "g":
		return "iface string"
	case 1:
		return "one"
	}
	return "none"
}

func bytes(b []byte) string {
	switch string(b) {
	case "GET", "PUT", "POST", "HEAD", "DELETE", "OPTIONS", "PATCH":
		return "method"
	}
	return "other"
}

func namedType(n Name) int {
	switch n {
	case "aa", "bb", "cc", "dd", "ee", "ff":
		return 1
	}
	return 0
}

func main() {
	words := []string{"", "a", "b", "c", "ab", "abc", "abd", "abe", "xyz", "abcde", "abcdf", "abcdg", "abcdef", "abcdefg", "\x80\xff\xfe\x01\x02\x03\x04",
		"abcdefgh", "\xff\xff\xff\xff\xff\xff\xff\xff", "\xff\xff\xff\xff\xff\xff\xff\xfe", "abcdefghi", "abcdefghj", "bbcdefghi", "abcdefghk", "abcdefghijklmnop",
		"abcdefghijklmnoq", "bbcdefghijklmnop", "abcdefghijklmnopq", "abcdefghijklmnopr", "abcdefgh-ijklmnopq", "abcdefgh-ijklmnopr", "abcdefghijklmnops",
		"a long string that shares its beginning 1", "a long string that shares its beginning 3", "a long string that shares its beginning 4", named, "9", "e", "f"}
	for range 2 {
		for _, w := range words {
			fmt.Print(many(w), " ")
		}
		fmt.Println()
	}
	for _, s := range []string{"x", "y", "z", "w", "v", "u", "q", "r"} {
		fmt.Print(tagless(s, "x"), " ", tagless(s, "y"), " ")
	}
	fmt.Println()
	for _, s := range []string{"a", "f", "g", "m", "dyn", "n"} {
		fmt.Print(mixed(s, "dyn"), " ", mixed(s, "a"), " ")
	}
	fmt.Println()
	for _, s := range []string{"one", "six", "eight", "zero"} {
		fmt.Print(flow(s), " ")
	}
	fmt.Println(iface("a"), iface(1), iface(Name("a")), bytes([]byte("POST")), bytes(nil), bytes([]byte("post")), namedType("ee"), namedType("e"))
}
