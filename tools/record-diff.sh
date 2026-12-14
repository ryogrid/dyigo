#!/bin/sh
# Records what the official toolchain does with the files and directories in tests/diff: the exit status
# on the first line, then standard output and standard error.
set -eu
cd "$(dirname "$0")/.."
go=$PWD/target/oracle/bin/go
[ -x "$go" ] || { echo "run tools/build-oracle.sh first" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for f in tests/diff/*.go tests/diff/*/; do
    f=${f%/}
    case $f in
        */fma.go) GOAMD64=v3 GOTOOLCHAIN=local "$go" build -o "$tmp/exe" "$f" ;; # from v3 on, operations are fused
        *.go) GOTOOLCHAIN=local "$go" build -o "$tmp/exe" "$f" ;;
        *) (cd "$f" && GOTOOLCHAIN=local CGO_ENABLED=1 "$go" build -o "$tmp/exe" .) ;;
    esac
    code=0
    "$tmp/exe" >"$tmp/out" 2>"$tmp/err" || code=$?
    { echo "exit $code"; cat "$tmp/out" "$tmp/err"; } >"${f%.go}.want"
done
