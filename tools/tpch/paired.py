#!/usr/bin/env python3
"""paired.py out base other...: ratios to the base in the same round, the median over the rounds,
and the geometric mean over the queries. The halves of the rounds show the spread."""
import math
import statistics
import sys

runs, digests = {}, {}
for line in open(sys.argv[1]):
    f = line.split()
    if len(f) == 9:
        runs[f[0], int(f[1]), int(f[2])] = [float(x) for x in f[3:8]]
        digests.setdefault((f[0], int(f[2])), set()).add(f[8])
base, *others = sys.argv[2:]
queries = sorted({k[2] for k in runs})
rounds = sorted({k[1] for k in runs})


def ratios(binary, column, rounds):
    out = {}
    for q in queries:
        pairs = [(runs.get((binary, r, q)), runs.get((base, r, q))) for r in rounds]
        values = [x[column] / y[column] for x, y in pairs if x and y and y[column]]
        if values:
            out[q] = statistics.median(values)
    return out


def mean(values):
    return math.exp(sum(map(math.log, values)) / len(values))


for b in others:
    cycles = ratios(b, 0, rounds)
    halves = [mean(ratios(b, 0, rounds[i::2]).values()) for i in (0, 1)]
    rest = [mean(ratios(b, i, rounds).values()) for i in (1, 2, 3)]
    print(f"{b}: cycles {mean(cycles.values()):.3f} (halves {halves[0]:.3f} {halves[1]:.3f}),",
          "instructions {:.3f}, branch misses {:.2f}, cache misses {:.2f}".format(*rest))
    differs = {q for q in queries if digests.get((b, q)) != digests.get((base, q))}
    print("  ", " ".join(f"Q{q} {v:.2f}{' DIFFERENT' if q in differs else ''}" for q, v in cycles.items()))
