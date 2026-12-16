#!/bin/bash
# Programs with Go assembly (design/goasm), built by dyigo and run under the stress modes of target/rt.sh; their output must
# be what gc's programs print (want.txt, from `go run` with the oracle). Usage: tests/goasm/run.sh [dyigo] [dir...]
cd "$(dirname "$0")"
DYIGO=${1:-../../target/debug/dyigo}; shift
dirs=${*:-$(ls -d */ | tr -d /)}
fail=0
for d in $dirs; do
  for o in "" -O0; do
    bin=$(mktemp)
    if ! $DYIGO build $o -o $bin ./$d > $bin.log 2>&1; then echo "FAIL $d $o: build"; cat $bin.log | head -5; fail=1; continue; fi
    for env in "" "DYIGO_GCSTRESS=1" "GODEBUG=clobberfree=1 GOGC=1"; do
      if env $env timeout 120 $bin > $bin.out 2>&1 && diff -q $d/want.txt $bin.out > /dev/null; then echo "ok   $d $o $env"; else echo "FAIL $d $o $env"; diff $d/want.txt $bin.out | head -5; fail=1; fi
    done
    rm -f $bin $bin.log $bin.out
  done
done
exit $fail
