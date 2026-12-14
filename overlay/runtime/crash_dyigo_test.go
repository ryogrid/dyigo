package runtime_test

import (
	"flag"
	"runtime"
	"fmt"
	"internal/testenv"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// buildTestProg builds the programs in testdata with dyigo, which `dyigo test` names in $DYIGO.
func buildTestProg(t *testing.T, binary string, flags ...string) (string, error) {
	compiler := os.Getenv("DYIGO")
	if compiler == "" {
		t.Skip("DYIGO is not set")
	}
	testprog.Lock()
	defer testprog.Unlock()
	if testprog.dir == "" {
		dir, err := os.MkdirTemp("", "go-build")
		if err != nil {
			t.Fatalf("failed to create temp directory: %v", err)
		}
		testprog.dir = dir
		toRemove = append(toRemove, dir)
		testprog.target = make(map[string]*buildexe)
	}
	name := strings.Join(append([]string{binary}, flags...), "_")
	target, ok := testprog.target[name]
	if !ok {
		target = &buildexe{}
		testprog.target[name] = target
		exe := filepath.Join(testprog.dir, name+".exe")
		src := filepath.Join(testprog.dir, name)
		os.RemoveAll(src)
		if err := os.CopyFS(src, os.DirFS("testdata/"+binary)); err != nil {
			t.Fatal(err)
		}
		// These have functions in assembly.
		for _, f := range []string{"cpuflags_amd64.go", "cpuflags_amd64.s", "framepointer.go", "framepointer_amd64.s", "callback_amd64.go"} {
			os.Remove(filepath.Join(src, f))
		}
		cmd := exec.Command(compiler, append(append([]string{"build"}, flags...), "-o", exe, src)...)
		if out, err := testenv.CleanCmdEnv(cmd).CombinedOutput(); err != nil {
			target.err = fmt.Errorf("building %s %v: %v\n%s", binary, flags, err, out)
		} else {
			target.exe = exe
		}
	}
	return target.exe, target.err
}

// The queues of the scheduler are tested in crates/rt/src/proc.rs.

func TestSchedLocalQueue(t *testing.T)      { t.Skip("a test of crates/rt") }
func TestSchedLocalQueueSteal(t *testing.T) { t.Skip("a test of crates/rt") }
func TestSchedLocalQueueEmpty(t *testing.T) { t.Skip("a test of crates/rt") }
func TestStealOrder(t *testing.T)           { t.Skip("a test of crates/rt") }

// Loops until the profile has contention of locks of the runtime, which is not recorded.
func TestRuntimeLockMetricsAndProfile(t *testing.T) { t.Skip("dyigo: no profile of locks of the runtime") }

// From test files that are not used.

var flagQuick = flag.Bool("quick", false, "skip slow tests, for a smoke test")

type struct32 struct{ a, b, c, d int64 }
type struct40 struct{ a, b, c, d, e int64 }

func crashViaPanic() { panic("for TestTracebackSystem") }
func crashViaTrap()  { runtime.Breakpoint() }

// growStackIter makes frames below its caller, in place of the function in stack_test.go.
func growStackIter(p *int, n int) {
	if n == 0 {
		*p = 1
		return
	}
	var x [100]byte
	x[n%100] = 1
	growStackIter(p, n-1)
	*p += int(x[0])
}

var sink uint64
