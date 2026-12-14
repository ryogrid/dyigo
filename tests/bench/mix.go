package main
import ("fmt";"time";"sort";"strings")
func fib(n int) int { if n<2 {return n}; return fib(n-1)+fib(n-2) }
type T struct{l,r *T}
func mk(d int)*T{ if d==0 {return &T{}}; return &T{mk(d-1),mk(d-1)} }
func t(n string,f func()){s:=time.Now();f();fmt.Printf("%-10s %v\n",n,time.Since(s).Round(time.Millisecond))}
func main(){
 t("fib",func(){fib(40)})
 t("matmul",func(){const n=400;var a,b,c [n][n]float64;for i:=range n{for j:=range n{a[i][j]=float64(i+j);b[i][j]=float64(i-j)}};for i:=range n{for j:=range n{s:=0.0;for k:=range n{s+=a[i][k]*b[k][j]};c[i][j]=s}}})
 t("tree",func(){for range 20{mk(18)}})
 t("map",func(){m:=map[int]int{};for i:=range 3000000{m[i*7]+=i}})
 t("sort",func(){x:=make([]int,3000000);for i:=range x{x[i]=(i*7919)%1000003};sort.Ints(x)})
 t("strings",func(){var b strings.Builder;for i:=range 2000000{fmt.Fprintf(&b,"%d,",i)};_=strings.Split(b.String(),",")})
 t("chan",func(){c:=make(chan int);go func(){for i:=range 300000{c<-i};close(c)}();for range c{}})
 t("spawn",func(){d:=make(chan int,100);for range 20000{go func(){d<-1}()};for range 20000{<-d}})
}
