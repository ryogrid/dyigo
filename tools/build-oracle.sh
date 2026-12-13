#!/bin/sh
# Builds the official go1.27.4 toolchain from a copy of reference/go into
# target/oracle. Needs an installed Go >= 1.24.6 as bootstrap compiler.
set -eu
cd "$(dirname "$0")/.."
dst=target/oracle
if [ -x $dst/bin/go ]; then
    echo "$dst already built: $($dst/bin/go version)"
    exit 0
fi
rm -rf $dst
mkdir -p $dst
(cd reference/go && git archive HEAD) | tar -x -C $dst
cp reference/go/VERSION $dst/VERSION
cd $dst/src
GOROOT_BOOTSTRAP=${GOROOT_BOOTSTRAP:-$(GOTOOLCHAIN=local go env GOROOT)} GOTOOLCHAIN=local ./make.bash
