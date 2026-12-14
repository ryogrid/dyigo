#!/bin/sh
# Records what the official toolchain does with tests/diff/*.go: the exit status
# on the first line, then standard output and standard error.
set -eu
cd "$(dirname "$0")/.."
go=$PWD/target/oracle/bin/go
[ -x "$go" ] || { echo "run tools/build-oracle.sh first" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for f in tests/diff/*.go; do
    GOTOOLCHAIN=local "$go" build -o "$tmp/exe" "$f"
    code=0
    "$tmp/exe" >"$tmp/out" 2>"$tmp/err" || code=$?
    { echo "exit $code"; cat "$tmp/out" "$tmp/err"; } >"${f%.go}.want"
done
