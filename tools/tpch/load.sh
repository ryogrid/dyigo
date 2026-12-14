#!/bin/bash
# load.sh binary: see README.
set -e; cd "$(dirname "$0")"; . ./env.sh; mkdir -p "$DIR/tsv"; cp "$GOLDEN"/{nation,region,supplier}.tsv "$DIR/tsv"
awk -F'\t' -v OFS='\t' -v D="$DIR/tsv" '
    FILENAME ~ /customer/ { if ($1 <= 7500) print > (D "/customer.tsv"); next }
    FILENAME ~ /orders/ { if ($3 <= 7500) { k[$2] = 1; print > (D "/orders.tsv") } next }
    FILENAME ~ /lineitem/ { if ($2 in k) print > (D "/lineitem.tsv"); next }
    FILENAME ~ /partsupp/ { if ($1 <= 40000) print > (D "/partsupp.tsv"); next }
    { if ($1 <= 40000) print > (D "/part.tsv") }' "$GOLDEN"/{customer,orders,lineitem,partsupp,part}.tsv
rm -rf "$DIR"/{A,B,C}; "$1" init -D "$DIR/A" >/dev/null
cat >> "$DIR/A/postgresql.conf" <<'C'
shared_buffers = 384MB
work_mem = 128MB
effective_cache_size = 1GB
checkpoint_timeout = 24h
max_wal_size = 1024GB
autovacuum = off
C
serve "$1" "$DIR/A" 55640; sql="$PG/bin/psql -h 127.0.0.1 -p 55640 -U postgres -d postgres -q"
$sql -f "$TPCH/pre.sql"
for t in region nation supplier customer part partsupp orders lineitem; do $sql -c "copy $t from stdin" < "$DIR/tsv/$t.tsv"; done
$sql -f "$TPCH/post.sql"; "$1" stop -D "$DIR/A" >/dev/null; wait; cp -a "$DIR/A" "$DIR/B"; cp -a "$DIR/A" "$DIR/C"
