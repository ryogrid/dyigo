package main

import (
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"time"
)

// Deadlines, closing while blocked, and sockets, which need the network poller.
func main() {
	r, w, err := os.Pipe()
	if err != nil {
		panic(err)
	}
	r.SetReadDeadline(time.Now().Add(20 * time.Millisecond))
	_, err = r.Read(make([]byte, 1))
	fmt.Println(errors.Is(err, os.ErrDeadlineExceeded))
	r.SetReadDeadline(time.Time{})
	go func() {
		time.Sleep(10 * time.Millisecond)
		w.Write([]byte("late"))
		time.Sleep(50 * time.Millisecond)
		r.Close()
	}()
	b := make([]byte, 10)
	n, err := r.Read(b)
	fmt.Println(string(b[:n]), err)
	_, err = r.Read(b)
	fmt.Println(errors.Is(err, os.ErrClosed))

	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		panic(err)
	}
	done := make(chan int)
	for i := range 20 {
		go func() {
			c, err := net.Dial("tcp", l.Addr().String())
			if err != nil {
				panic(err)
			}
			fmt.Fprintf(c, "%d", i)
			c.(*net.TCPConn).CloseWrite()
			b, _ := io.ReadAll(c)
			done <- len(b)
		}()
	}
	go func() {
		for {
			c, err := l.Accept()
			if err != nil {
				return
			}
			go func() {
				b, _ := io.ReadAll(c)
				c.Write(append(b, "!"...))
				c.Close()
			}()
		}
	}()
	sum := 0
	for range 20 {
		sum += <-done
	}
	fmt.Println(sum)
	l.Close()
}
