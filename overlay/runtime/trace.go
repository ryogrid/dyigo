package runtime

import _ "unsafe" // for go:linkname

// The execution tracer is not implemented. Oracle: trace.go, traceruntime.go.

type traceLocker struct{}

func traceAcquire() traceLocker { return traceLocker{} }
func traceRelease(traceLocker)  {}

func (traceLocker) ok() bool           { return false }
func (traceLocker) GoSwitch(*g, bool) {}

func (traceLocker) GCStart()                                         {}
func (traceLocker) GCDone()                                          {}
func (traceLocker) GCActive()                                        {}
func (traceLocker) GCSweepStart()                                    {}
func (traceLocker) GCSweepSpan(bytesSwept uintptr)                   {}
func (traceLocker) GCSweepDone()                                     {}
func (traceLocker) GCMarkAssistStart()                               {}
func (traceLocker) GCMarkAssistDone()                                {}
func (traceLocker) GoUnpark(gp *g, skip int)                         {}
func (traceLocker) HeapAlloc(live uint64)                            {}
func (traceLocker) HeapGoal()                                        {}
func (traceLocker) HeapObjectAlloc(addr uintptr, typ *_type)         {}
func (traceLocker) HeapObjectFree(addr uintptr)                      {}
func (traceLocker) SpanAlloc(s *mspan)                               {}
func (traceLocker) SpanFree(s *mspan)                                {}

func traceAllocFreeEnabled() bool { return false }

type traceBlockReason uint8

// For gopark, which does not use them.
const (
	traceBlockGeneric traceBlockReason = iota
	traceBlockForever
	traceBlockNet
	traceBlockSelect
	traceBlockCondWait
	traceBlockSync
	traceBlockChanSend
	traceBlockChanRecv
	traceBlockGCMarkAssist
	traceBlockGCSweep
	traceBlockSystemGoroutine
	traceBlockPreempted
	traceBlockDebugCall
	traceBlockUntilGCEnds
	traceBlockSleep
	traceBlockGCWeakToStrongWait
	traceBlockSynctest
)

// StartTrace enables tracing for the current process.
func StartTrace() error { return errorString("the execution tracer is not implemented") }

// StopTrace stops tracing, if it was previously enabled.
func StopTrace() {}

// ReadTrace returns the next chunk of binary tracing data, nil at the end.
func ReadTrace() []byte { return nil }

//go:linkname traceAdvance
func traceAdvance(stopTrace bool) { throw("the execution tracer is not implemented") }

//go:linkname traceClockNow
func traceClockNow() uint64 { return uint64(nanotime()) }

//go:linkname runtime_traceClockUnitsPerSecond runtime/trace.runtime_traceClockUnitsPerSecond
func runtime_traceClockUnitsPerSecond() uint64 { return 1e9 }

//go:linkname trace_userTaskCreate runtime/trace.userTaskCreate
func trace_userTaskCreate(id, parentID uint64, taskType string) {}

//go:linkname trace_userTaskEnd runtime/trace.userTaskEnd
func trace_userTaskEnd(id uint64) {}

//go:linkname trace_userRegion runtime/trace.userRegion
func trace_userRegion(id, mode uint64, name string) {}

//go:linkname trace_userLog runtime/trace.userLog
func trace_userLog(id uint64, category, message string) {}
