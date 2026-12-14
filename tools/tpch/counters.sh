#!/bin/bash
# counters.sh out binary...: REP (15) rounds over the queries QS; each is run by all servers, one after the other.
# A line of the result: binary, round, query, cycles, instructions, branch misses and cache misses of the
# server in user mode, elapsed seconds, digest of the rows.
out=$(realpath "$1"); shift; cd "$(dirname "$0")"; . ./env.sh
QS=${QS:-1 2 3 4 5 6 7 8 9 10 11 12 13 14 16 18 19 22}; d=(A B C); i=0; pids=()
exec 8>"$DIR/lock"; flock 8; : > "$out"
run() { "$TARGET/tpch-runner" -port $1 -db postgres -user postgres -password postgres -digest -per-query-timeout 120s -parallel-workers ${W:-0} -queries $2; }
for b in "$@"; do
    serve "$b" "$DIR/${d[i]}" $((55640 + i)); run $((55640 + i)) "${QS// /,}" > /dev/null
    read -r p < "$DIR/${d[i]}/postmaster.pid"; pids+=("$p"); i=$((i + 1))
done
for r in $(seq ${REP:-15}); do for q in $QS; do i=0; for b in "$@"; do
    export -f run; export TARGET
    text=$(perf stat -x, -o "$DIR/stat" -e cycles:u,instructions:u,branch-misses:u,cache-misses:u -p ${pids[i]} -- bash -c "run $((55640 + i)) $q")
    echo "$(basename "$b") $r $q $(awk -F, '/:u/ { printf "%s ", $1 }' "$DIR/stat")" \
        "$(grep -oP 'elapsed=\K[0-9.]+' <<< "$text" | awk '{ s += $1 } END { print s }') $(sed 's/elapsed=[^ ]*//g; s/ordered=[^ ]* //' <<< "$text" | md5sum | cut -c1-8)" >> "$out"
    i=$((i + 1))
done; done; done
i=0; for b in "$@"; do "$b" stop -D "$DIR/${d[i]}" >/dev/null; i=$((i + 1)); done; wait
python3 paired.py "$out" $(for b in "$@"; do basename "$b"; done)
