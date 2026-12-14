package main

import (
	"embed"
	"fmt"
	"io/fs"
)

type text string

//go:embed data/a.txt
var s text

//go:embed "data/sub/b.txt"
var b []byte

//go:embed data
//go:embed data/.h *.mod
var tree embed.FS

//go:embed all:data
var all embed.FS

func list(f embed.FS) {
	fs.WalkDir(f, ".", func(path string, d fs.DirEntry, err error) error {
		i, _ := d.Info()
		fmt.Println(path, d.IsDir(), i.Size(), i.Mode(), err)
		return nil
	})
}

func main() {
	fmt.Printf("%q %q %d\n", s, b, cap(b))
	b[0] = 'T'
	fmt.Printf("%q\n", b)
	list(tree)
	list(all)
	x, err := tree.ReadFile("data/sub/b.txt")
	fmt.Printf("%q %v\n", x, err)
	_, err = tree.ReadFile("data/none")
	fmt.Println(err)
}
