// Times in milliseconds, the best of 7, of some typical uses of the library.
package main
import ("encoding/json";"fmt";"time";"regexp";"strings";"sort";"container/heap";"container/list";"bytes")
type P struct{ Name string; Age int; Tags []string; M map[string]float64 }
type H []int
func (h H) Len() int{return len(h)}; func (h H) Less(i,j int)bool{return h[i]<h[j]}; func (h H) Swap(i,j int){h[i],h[j]=h[j],h[i]}
func (h *H) Push(x any){*h=append(*h,x.(int))}; func (h *H) Pop() any { o:=*h; x:=o[len(o)-1]; *h=o[:len(o)-1]; return x }
func t(n string, f func()) { f(); b:=time.Hour; for range 7 { s:=time.Now(); f(); b=min(b,time.Since(s)) }; fmt.Printf("%s %.1f ", n, float64(b.Microseconds())/1000) }
func main(){
 p := P{"abc", 42, []string{"x","y"}, map[string]float64{"a":1.5,"b":2}}; js,_ := json.Marshal(p)
 t("marshal", func(){ for range 20000 { json.Marshal(p) } })
 t("unmarshal", func(){ for range 20000 { var q P; json.Unmarshal(js,&q) } })
 re := regexp.MustCompile(`(\w+)@(\w+)\.com`); txt := strings.Repeat("hello foo@bar.com world ", 100)
 t("regexp", func(){ for range 50 { re.FindAllStringSubmatch(txt,-1) } })
 t("heap", func(){ h:=&H{}; for i:=range 100000 { heap.Push(h,(i*7919)%100003) }; for h.Len()>0 { heap.Pop(h) } })
 t("list", func(){ l:=list.New(); for i:=range 100000 { l.PushBack(i) }; n:=0; for e:=l.Front();e!=nil;e=e.Next(){ n+=e.Value.(int) } })
 w := strings.Fields(strings.Repeat("the quick brown fox jumps over the lazy dog ", 2000))
 t("words", func(){ m:=map[string]int{}; for range 5 { for _,x:=range w { m[x]++ } }; k:=[]string{}; for x:=range m {k=append(k,x)}; sort.Strings(k) })
 t("sortslice", func(){ x:=make([]P,20000); for i:=range x {x[i].Age=(i*7919)%20011}; sort.Slice(x,func(i,j int)bool{return x[i].Age<x[j].Age}) })
 t("sprintf", func(){ for i:=range 100000 { _ = fmt.Sprintf("%s-%d-%v", "a", i, 2.5) } })
 t("buffer", func(){ var b bytes.Buffer; for i:=range 1000000 { b.WriteByte(byte(i)); if b.Len()>1000 {b.Reset()} } })
 t("split", func(){ for range 100 { strings.Split(txt," "); strings.Replace(txt,"foo","quux",-1); strings.ToUpper(txt); strings.Index(txt,"zzz") } })
 fmt.Println() }
