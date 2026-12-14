#!/usr/bin/env python3
"""Compares decisions of the escape analysis with those of gc without inlining.

usage: tools/compare-escape.py [-v] package...

Counts allocations per line and kind, and parameters per function. "unsafe" lines are those
where gc allocates on the heap and dyigo does not; they need an explanation.
"""
import collections, os, re, subprocess, sys

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
go = os.path.realpath(root + "/target/oracle/bin/go")
if not os.path.exists(go):
    go = "/home/ryo/work/diygo/target/oracle/bin/go"
goroot = os.path.dirname(os.path.dirname(go))
verbose = "-v" in sys.argv
packages = [a for a in sys.argv[1:] if a != "-v"]

def kind(text):
    for pattern, k in [
        (r"^func literal", "func"), (r"^make\(", "make"), (r"^new\(|^&", "new"), (r"^append$", "append"), (r"^\.\.\. argument", "slice"),
        (r"^\[\].*\{\.*\}$", "slice"), (r"^map\[.*\{\.*\}$", "make"), (r"^(string|\[\]byte|\[\]rune)\(", "convert"), (r"^\(\[\](byte|rune)\)\(", "convert"),
    ]:
        if re.match(pattern, text):
            return k
    if re.search(r'" \+|\+ "| \+ ', text):
        return "concat"
    return "iface"

def position(p):
    f, line = p.split(":")[:2]
    return os.path.normpath(f).split("/src/")[-1], int(line)

def official(pkg):
    env = dict(os.environ, GOTOOLCHAIN="local", GOFLAGS="-mod=mod", CGO_ENABLED="0")
    r = subprocess.run([go, "build", "-tags=purego,math_big_pure_go", f"-gcflags={pkg}=-m=1 -l", pkg], capture_output=True, text=True, env=env, cwd=goroot + "/src")
    if r.returncode:
        sys.exit(r.stderr)
    allocs, params = {}, {}
    for l in r.stderr.splitlines():
        m = re.match(r"^(\S+?:\d+:\d+): (.*)$", l)
        if not m:
            continue
        pos, text = position(m[1]), m[2]
        if t := re.match(r"^moved to heap: (.*)", text):
            name = re.sub(r"^#(state|next)\d*$", r".\1", t[1])
            if not re.match(r"^(#|\.autotmp)", name):
                params.setdefault((pos[0], "moved " + name), set()).add(pos[1])
        elif t := re.match(r"^leaking param( content)?: (\S+)(.*)", text):
            s = "content" if t[1] else "results" if t[3] else "heap"
            key = (*pos, t[2])
            rank = ["none", "results", "content", "heap"]
            params[key] = max(params.get(key, "none"), s, key=rank.index)
        elif t := re.match(r"^(.*) escapes to heap$", text):
            allocs.setdefault((*pos, kind(t[1])), []).append(True)
        elif t := re.match(r"^(.*) does not escape$", text):
            if re.match(r"^[\w.]+$", t[1]):
                params.setdefault((*pos, t[1]), "none")
            if not re.match(r"^\w+$", t[1]):
                allocs.setdefault((*pos, kind(t[1])), []).append(False)
        elif "zero-copy" in text:
            pass
    return allocs, params

def parse(text):
    allocs, params, moved = {}, {}, collections.defaultdict(set)
    for l in set(text.splitlines()):
        m = re.match(r"^(\S+?:\d+:\d+): (\S+) (.*)$", l)
        if not m:
            continue
        pos = position(m[1])
        if m[2] == "param":
            name, s = m[3].split(" ", 1)
            params[(*pos, name)] = s.split(" ")[0]
        elif m[2] == "moved":
            if not m[3].startswith(".t") and m[3] != " ":
                moved[(pos[0], "moved " + m[3])].add(pos[1])
        else:
            allocs.setdefault((*pos, m[2]), []).append(m[3].startswith("Heap"))
    return allocs, params, moved

total = collections.Counter()
for pkg in packages:
    r = subprocess.run([root + "/target/debug/dyigo", "escape", "-pkg", pkg], capture_output=True, text=True, env=dict(os.environ, DYIGO_GOROOT=goroot))
    if r.returncode:
        sys.exit(r.stderr)
    (ga, gp), (oa, op, om) = official(pkg), parse(r.stdout)
    inside = lambda f: os.path.dirname(f) == pkg
    for k in sorted(k for k in oa if k in ga and inside(k[0])):
        g, o = any(ga[k]), any(oa[k])
        c = "same" if g == o else "unsafe" if g else "missed"
        total["allocations " + c] += 1
        if c == "unsafe" or (verbose and c == "missed"):
            print(f"{c}: {k[0]}:{k[1]} {k[2]} gc {ga[k]} dyigo {oa[k]}")
    rank = ["none", "results", "content", "heap"]
    for k in sorted(k for k in op if k in gp and inside(k[0])):
        g, o = rank.index(gp[k]), rank.index(op[k])
        c = "same" if g == o else "unsafe" if g > o else "missed"
        total["parameters " + c] += 1
        if c == "unsafe" or (verbose and c == "missed"):
            print(f"{c}: {k[0]}:{k[1]} parameter {k[2]}: gc {gp[k]}, dyigo {op[k]}")
    for k in sorted(set(om) | {k for k in gp if len(k) == 2}, key=str):
        if not inside(k[0]):
            continue
        g, o = bool(gp.get(k)), bool(om.get(k))
        c = "same" if g == o else "unsafe" if g > o else "missed"
        total["variables " + c] += 1
        if c != "same" and (verbose or c == "unsafe"):
            print(f"{c}: {k[0]} {k[1]}: gc lines {sorted(gp.get(k, ()))}, dyigo functions {sorted(om.get(k, ()))}")
for k, n in sorted(total.items()):
    print(f"{k}: {n}")
