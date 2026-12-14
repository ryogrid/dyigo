#!/bin/sh
# Runs the tests of write barriers and of loops over arrays in several modes and with several numbers of processors.
# usage: tests/gc/run.sh [seconds per kind and mode, default 0.05] [kinds...]
set -e
cd "$(dirname "$0")/../.."
dyigo=${DYIGO:-target/debug/dyigo}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
"$dyigo" build -o "$out/barriers" tests/gc/barriers.go
"$dyigo" build -o "$out/ends" tests/gc/ends.go
export DURATION=${1:-0.05}s
[ $# -gt 0 ] && shift
for procs in 1 2 4 16; do
	for mode in "GODEBUG=clobberfree=1" \
		"GODEBUG=clobberfree=1,gccheckmark=1" \
		"DYIGO_GCSTRESS=1 GODEBUG=clobberfree=1,gccheckmark=1" \
		"DYIGO_GCSTRESS=1 GODEBUG=clobberfree=1,gcstoptheworld=1" \
		"GOGC=5 GODEBUG=clobberfree=1"; do
		echo "GOMAXPROCS=$procs $mode: $(env GOMAXPROCS=$procs $mode timeout 600 "$out/barriers" "$@" 2>&1 | head -30)" \
			"$(env GOMAXPROCS=$procs $mode timeout 600 "$out/ends" 2>&1 | head -30)"
	done
done
