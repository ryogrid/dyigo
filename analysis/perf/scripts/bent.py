#!/usr/bin/env python3
"""The benchmarks of bent (golang/benchmarks/cmd/bent) built by gc with GOAMD64=v3 and by dyigo, run alternately.

bent.py get|build|run [N] [suite...]   (directories under target/gobench/work)

Uses bent's own lists: configs/suites.toml and configs/benchmarks-100.toml. Fetching uses gc's `go get`, as bent does; dyigo then
finds the modules in the module cache.
"""
import os, re, shutil, subprocess, sys, time, tomllib

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../target/gobench")
REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../.."))
BENT = os.path.join(HERE, "benchmarks/cmd/bent/configs")
WORK = os.path.join(HERE, "work")
GO = os.path.join(REPO, "target/oracle/bin/go")
DYIGO = os.path.join(REPO, "target/release/dyigo")


def load():
    suites = {s["Name"]: s for s in tomllib.load(open(os.path.join(BENT, "suites.toml"), "rb"))["Suites"]}
    benches = {}
    for b in tomllib.load(open(os.path.join(BENT, "benchmarks-100.toml"), "rb"))["Benchmarks"]:
        if b.get("Disabled"):
            continue
        benches.setdefault(b["Suite"], []).append(b["Benchmarks"])
    return {name: (suites[name], pats) for name, pats in benches.items()}


def env(**kw):
    e = dict(os.environ)
    e.pop("GOFLAGS", None)
    e["GOOS"] = "linux"
    e.update(kw)
    return e


def get(todo):
    for name, (s, _) in todo.items():
        d = os.path.join(WORK, "build", name)
        os.makedirs(d, exist_ok=True)
        open(os.path.join(d, "go.mod"), "w").write("module build\n\ngo 1.25\n")
        r = subprocess.run([GO, "get", "-t", s["Repo"] + s["Version"]], cwd=d, env=env(), capture_output=True, text=True)
        print(f"get {name}: {'ok' if r.returncode == 0 else 'FAIL ' + r.stderr.strip().splitlines()[-1]}", flush=True)


def build(todo):
    os.makedirs(os.path.join(WORK, "bin"), exist_ok=True)
    log = open(os.path.join(WORK, "build.log"), "a")
    for name, (s, _) in todo.items():
        d = os.path.join(WORK, "build", name)
        flags = s.get("BuildFlags", [])
        for kind, cmd, e in [
            ("gc", [GO, "test", "-vet=off", "-c", "-o", os.path.join(WORK, "bin", name + ".gc")] + flags + [s["Repo"]], env(GOAMD64="v3")),
            ("dy", [DYIGO, "test", "-c", "-o", os.path.join(WORK, "bin", name + ".dy")] + flags + [s["Repo"]], env()),
        ]:
            # BENT_ONLY=dy or gc: build only that one.
            if os.environ.get("BENT_ONLY", kind) != kind:
                continue
            t = time.time()
            r = subprocess.run(cmd, cwd=d, env=e, capture_output=True, text=True)
            msg = "ok" if r.returncode == 0 else "FAIL"
            print(f"build {name} {kind}: {msg} {time.time() - t:.1f} s", flush=True)
            log.write(f"=== {name} {kind} {msg}\n{r.stdout}{r.stderr}\n")
            log.flush()


def rundir(name, s):
    """A writable copy of the package's directory, since tests may read testdata or write files."""
    d = os.path.join(WORK, "run", name)
    if not os.path.isdir(d):
        src = subprocess.run([GO, "list", "-f", "{{.Dir}}", s["Repo"]], cwd=os.path.join(WORK, "build", name), env=env(),
                             capture_output=True, text=True).stdout.strip()
        shutil.copytree(src, d)
        for root, dirs, files in os.walk(d):
            os.chmod(root, 0o755)
            for f in files:
                os.chmod(os.path.join(root, f), 0o644)
    return d


def run(todo, rounds):
    out = {k: open(os.path.join(WORK, f"results.{k}.txt"), "a") for k in ("gc", "dy")}
    for r in range(rounds):
        for name, (s, pats) in todo.items():
            order = ["gc", "dy"] if r % 2 == 0 else ["dy", "gc"]
            for kind in order:
                exe = os.path.join(WORK, "bin", f"{name}.{kind}")
                if not (os.path.exists(os.path.join(WORK, "bin", f"{name}.gc")) and os.path.exists(os.path.join(WORK, "bin", f"{name}.dy"))):
                    continue
                # One run per pattern, as bent does: -test.bench splits a pattern at "/" for sub-benchmarks, which a group of
                # alternatives would hide.
                for pat in pats:
                    cmd = [exe, "-test.run=^$", "-test.bench=" + pat, "-test.benchmem", "-test.short", "-test.count=1", "-test.timeout=20m"]
                    res = subprocess.run(cmd, cwd=rundir(name, s), env=env(GOGC="100"), capture_output=True, text=True)
                    out[kind].write(res.stdout)
                    out[kind].flush()
                    if res.returncode != 0:
                        print(f"run {name} {kind} round {r}: exit {res.returncode}: {res.stderr.strip()[-300:]}", flush=True)
        print(f"round {r + 1} done {time.strftime('%H:%M:%S')}", flush=True)


def main():
    todo = load()
    what, args = sys.argv[1], sys.argv[2:]
    rounds = int(args.pop(0)) if args and args[0].isdigit() else 1
    if args:
        todo = {k: v for k, v in todo.items() if k in args}
    if what == "get":
        get(todo)
    elif what == "build":
        build(todo)
    elif what == "run":
        run(todo, rounds)


if __name__ == "__main__":
    main()
