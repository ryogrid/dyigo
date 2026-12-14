// The timer goroutine must not be counted twice as running when a timer is reset
// around the time it expires: the deadlock at the end has to be found.
package main

import "time"

func main() {
	t := time.AfterFunc(time.Hour, func() {})
	for i := range 3000 {
		t.Reset(time.Duration(20+i%100) * time.Microsecond)
		for s := time.Now(); time.Since(s) < time.Duration(80+i%100)*time.Microsecond; {
		}
	}
	t.Stop()
	println("end")
	<-make(chan int)
}
