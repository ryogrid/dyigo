# TARGET has tpch-runner; DIR gets the data; PG is an installation of PostgreSQL (psql, libpq); GOLDEN has the
# tables of TPC-H as text for `copy`, TPCH the files pre.sql and post.sql.
main=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
TARGET=${TARGET:-$main/target}; DIR=${DIR:-$TARGET/tpch-small}; TPCH=${TPCH:-$TARGET/tpch}
PG=${PG:-$HOME/work/goopg/goopg/postgres/local_install}
GOLDEN=${GOLDEN:-$HOME/work/goopg/goopg/bench/tpch/runtime_goopg/tpch-golden-20261015}
export LD_LIBRARY_PATH=$PG/lib GOGC=${GOGC:-100} GOMEMLIMIT=${GOMEMLIMIT:-3GiB} GOOPG_ANALYZE_SEED=20260905
serve() { # binary, data, port: starts a server and waits for it
    systemd-run --user --scope -q -p TasksMax=1000 -p MemoryMax=3G -p MemorySwapMax=0 "$1" start -D "$2" --listen "127.0.0.1:$3" >"$2.log" 2>&1 8>&- &
    for _ in $(seq 120); do "$PG/bin/psql" -h 127.0.0.1 -p "$3" -U postgres -d postgres -Atc 'select 1' >/dev/null 2>&1 && return; sleep .5; done
    echo "$1 does not start" >&2; exit 1
}
