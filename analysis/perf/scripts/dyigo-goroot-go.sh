#!/bin/sh
# A `go` command for sweet (golang/benchmarks/sweet), which builds its programs with `go build -o OUT [flags]` in the package's
# directory: `go build` goes to dyigo, everything else to the official toolchain. Install as DYROOT/bin/go and point a sweet
# configuration's goroot at DYROOT. REPO is the dyigo tree.
REPO=${DYIGO_REPO:-$(cd "$(dirname "$0")/../../.." && pwd)}
REAL=$REPO/target/oracle
if [ "$1" = build ]; then
  shift
  out=""; pkgs=""
  while [ $# -gt 0 ]; do
    case "$1" in
      -o) out=$2; shift 2 ;;
      -o=*) out=${1#-o=}; shift ;;
      -tags|-ldflags|-gcflags|-asmflags|-pgo|-trimpath=*|-mod) shift 2 ;;
      -*) shift ;;
      *) pkgs="$pkgs $1"; shift ;;
    esac
  done
  [ -z "$pkgs" ] && pkgs=.
  # An output directory gets the name of the package's directory, as with go build.
  if [ -d "$out" ]; then
    out="$out/$(basename "$(cd "$(echo $pkgs | awk '{print $1}')" && pwd)")"
  fi
  exec "$REPO/target/release/dyigo" build -o "$out" $pkgs
fi
GOROOT=$REAL exec "$REAL/bin/go" "$@"
