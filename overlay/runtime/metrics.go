package runtime

import (
	"internal/godebugs"
	"unsafe"
)

// The metrics that packages register with internal/godebug, and some of memory. All
// others have KindBad, which means unsupported. Oracle: metrics.go.

type metricKind int

const (
	// These values must be kept identical to their corresponding Kind* values
	// in the runtime/metrics package.
	metricKindBad metricKind = iota
	metricKindUint64
	metricKindFloat64
	metricKindFloat64Histogram
)

// metricSample is a runtime copy of runtime/metrics.Sample and
// must be kept structurally identical to that type.
type metricSample struct {
	name  string
	value metricValue
}

// metricValue is a runtime copy of runtime/metrics.Value and
// must be kept structurally identical to that type.
type metricValue struct {
	kind    metricKind
	scalar  uint64         // contains scalar values for scalar Kinds.
	pointer unsafe.Pointer // contains non-scalar values.
}

var metrics struct {
	m map[string]func() uint64
}

// metricsSema protects metrics. It is no mutex, since reading may stop the world.
var metricsSema uint32 = 1

// initMetrics makes the map; metricsSema is held.
func initMetrics() {
	if metrics.m != nil {
		return
	}
	mem := func(read func(*rtMemStats) uint64) func() uint64 {
		return func() uint64 {
			var s rtMemStats
			rt_memstats(&s)
			return read(&s)
		}
	}
	metrics.m = map[string]func() uint64{
		"/gc/cycles/total:gc-cycles":   mem(func(s *rtMemStats) uint64 { return s.numGC }),
		"/gc/heap/allocs:bytes":        mem(func(s *rtMemStats) uint64 { return s.totalAlloc }),
		"/gc/heap/allocs:objects":      mem(func(s *rtMemStats) uint64 { return s.mallocs }),
		"/gc/heap/frees:bytes":         mem(func(s *rtMemStats) uint64 { return s.totalAlloc - s.alloc }),
		"/gc/heap/frees:objects":       mem(func(s *rtMemStats) uint64 { return s.mallocs - s.objects }),
		"/gc/heap/goal:bytes":          mem(func(s *rtMemStats) uint64 { return s.nextGC }),
		"/gc/heap/objects:objects":     mem(func(s *rtMemStats) uint64 { return s.objects }),
		"/memory/classes/total:bytes":  mem(func(s *rtMemStats) uint64 { return s.sys }),
		"/sched/gomaxprocs:threads":    func() uint64 { return uint64(GOMAXPROCS(0)) },
		"/sched/goroutines:goroutines": func() uint64 { return uint64(NumGoroutine()) },
	}
	for _, info := range godebugs.All {
		if !info.Opaque {
			metrics.m["/godebug/non-default-behavior/"+info.Name+":events"] = func() uint64 { return 0 }
		}
	}
}

//go:linkname godebug_registerMetric internal/godebug.registerMetric
func godebug_registerMetric(name string, read func() uint64) {
	semacquire(&metricsSema)
	initMetrics()
	metrics.m[name] = read
	semrelease(&metricsSema)
}

//go:linkname readMetrics runtime/metrics.runtime_readMetrics
func readMetrics(samplesp unsafe.Pointer, len int, cap int) {
	semacquire(&metricsSema)
	initMetrics()
	samples := unsafe.Slice((*metricSample)(samplesp), len)
	for i := range samples {
		s := &samples[i]
		read := metrics.m[s.name]
		if read == nil {
			s.value.kind = metricKindBad
			continue
		}
		s.value.kind = metricKindUint64
		s.value.scalar = read()
	}
	semrelease(&metricsSema)
}
