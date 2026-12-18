#!/bin/bash
# Builds fftbench with gc (GOAMD64=v3) and dyigo (its default target, and -march=v3), and c/fft.c with gcc (-O2 and -O3, both
# -march=x86-64-v3), checks that the outputs agree, and times them:
# ROUNDS rounds (default 7), the binaries interleaved with the order rotated each round, each run pinned to CPU $CPU (default 2).
# Prints the median time per transform of each case and of the whole run, and the spread of each binary's runs. The check of the
# outputs is an exact match of the text without the round-trip errors among the Go binaries, and of the strongest bins for the C
# ones, whose noise comes from another generator. Run from the repository root or from this directory.
set -e
cd "$(dirname "$0")"
ROOT=$(cd ../.. && pwd)
GO=${GO:-$ROOT/target/oracle/bin/go}
DYIGO=${DYIGO:-$ROOT/target/release/dyigo}
if [ -z "$OUT" ]; then OUT=$(mktemp -d); trap 'rm -rf "$OUT"' EXIT; fi
ROUNDS=${ROUNDS:-7}
CPU=${CPU:-2}
GOAMD64=v3 "$GO" build -o "$OUT/gc-v3" .
"$DYIGO" build -o "$OUT/dyigo" .
"$DYIGO" build -march=v3 -o "$OUT/dyigo-v3" .
CC=${CC:-gcc}
"$CC" -O2 -march=x86-64-v3 -o "$OUT/gcc-O2-v3" c/fft.c -lm
"$CC" -O3 -march=x86-64-v3 -o "$OUT/gcc-O3-v3" c/fft.c -lm
GOBINS="gc-v3 dyigo dyigo-v3"
BINS="$GOBINS gcc-O2-v3 gcc-O3-v3"
for b in $GOBINS; do "$OUT/$b" -time=false | sed 's/ err=[^ ]*//' > "$OUT/$b.check"; done
for b in $GOBINS; do cmp -s "$OUT/gc-v3.check" "$OUT/$b.check" || { echo "outputs differ: $b"; exit 1; }; done
for b in $BINS; do "$OUT/$b" -time=false | grep -o 'peaks=.*]' > "$OUT/$b.peaks"; done
for b in $BINS; do cmp -s "$OUT/gc-v3.peaks" "$OUT/$b.peaks" || { echo "strongest bins differ: $b"; exit 1; }; done
set -- $BINS
for r in $(seq "$ROUNDS"); do
  for b in "$@"; do taskset -c "$CPU" "$OUT/$b" > "$OUT/$b.$r"; done
  set -- "${@:2}" "$1" # rotate
done
python3 - "$OUT" "$ROUNDS" $BINS <<'P'
import re, statistics, sys
out, rounds, bins = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
unit = {"ns": 1e-3, "µs": 1, "ms": 1e3, "s": 1e6}
def us(s):
    m = re.fullmatch(r"([\d.]+)(ns|µs|ms|s)", s)
    return float(m[1]) * unit[m[2]]
data = {}
for b in bins:
    for r in range(1, rounds + 1):
        for line in open(f"{out}/{b}.{r}"):
            f = line.split()
            if f[0] == "total":
                key, v = "total (s)", us(f[1]) / 1e6
            else:
                key, v = f"{f[0]} {f[1]}", us(line.split("per_fft=")[1].strip())
            data.setdefault(key, {}).setdefault(b, []).append(v)
print("| case | " + " | ".join(f"{b} (µs)" for b in bins) + " | " + " | ".join(f"{b} / gc-v3" for b in bins[1:]) + " | spread " + " / ".join(bins) + " |")
print("|---" * (2 * len(bins)) + "|")
for key, d in data.items():
    med = {b: statistics.median(d[b]) for b in bins}
    spread = " / ".join(f"{(max(d[b]) - min(d[b])) / med[b] * 100:.0f}" for b in bins) + " %"
    print(f"| {key} | " + " | ".join(f"{med[b]:.3f}" if key.startswith("total") else f"{med[b]:.1f}" for b in bins) + " | " + " | ".join(f"{med[b] / med[bins[0]]:.3f}" for b in bins[1:]) + f" | {spread} |")
P
