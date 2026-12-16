#!/usr/bin/env python3
"""summary.py base.txt other.txt: medians per benchmark (by package and name), ratios other/base, geometric means per unit."""
import collections, math, re, statistics, sys


def load(path):
    d = collections.defaultdict(lambda: collections.defaultdict(list))
    pkg = None
    for line in open(path):
        if line.startswith("pkg:"):
            pkg = line.split()[1]
        m = re.match(r"^(Benchmark\S+)\s+\d+\s+(.*)$", line)
        if m:
            name = re.sub(r"-\d+$", "", m.group(1))
            f = m.group(2).split()
            for i in range(0, len(f) - 1, 2):
                d[(pkg, name)][f[i + 1]].append(float(f[i]))
    return d


base, other = load(sys.argv[1]), load(sys.argv[2])
units = sorted({u for k in base for u in base[k]})
rows = []
for u in units:
    r = []
    for k in base:
        a, b = base[k].get(u), other.get(k, {}).get(u)
        if a and b:
            ma, mb = statistics.median(a), statistics.median(b)
            if ma > 0 and mb > 0:
                r.append(mb / ma)
                if u in ("ns/op", "sec/op"):
                    rows.append((mb / ma, k))
    if r:
        print(f"{u:>20}: {len(r):3} benchmarks, geomean other/base {math.exp(sum(map(math.log, r)) / len(r)):.3f}")
rows.sort()
print(f"time: {len(rows)} benchmarks, other faster by >5 %: {sum(1 for x, _ in rows if x < 0.95)}, slower by >5 %: {sum(1 for x, _ in rows if x > 1.05)}")
print("fastest:")
for x, (p, n) in rows[:10]:
    print(f"  {x:6.2f}  {p} {n}")
print("slowest:")
for x, (p, n) in rows[max(10, len(rows) - 10):]:
    print(f"  {x:6.2f}  {p} {n}")

if len(sys.argv) > 3 and sys.argv[3] == "-md":
    print("\n| Package | Benchmark | base | other | other/base |\n|---|---|---|---|---|")
    for k in sorted(base):
        u = "ns/op" if "ns/op" in base[k] else ("sec/op" if "sec/op" in base[k] else None)
        if u and k in other and other[k].get(u):
            a, b = statistics.median(base[k][u]), statistics.median(other[k][u])
            fmt = lambda v: f"{v/1e9:.3g} s" if v >= 1e9 else f"{v/1e6:.3g} ms" if v >= 1e6 else f"{v/1e3:.3g} µs" if v >= 1e3 else f"{v:.3g} ns"
            print(f"| {k[0]} | {k[1].removeprefix('Benchmark')} | {fmt(a)} | {fmt(b)} | {b/a:.2f} |")
