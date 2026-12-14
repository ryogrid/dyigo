package runtime_test

import (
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
		cmd := exec.Command(compiler, append(append([]string{"build"}, flags...), "-o", exe, "testdata/"+binary)...)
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
