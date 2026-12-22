#!/bin/sh
# Muchas semillas de una vez, sin guardarlas: many.sh <primera semilla> <cantidad por parte>
set -e
cd "$(dirname "$0")/../.."
node="${T4_NODE:-$HOME/.local/opt/node-v26.14.0/bin/node}"
t3="${T4_T3CODE:-$HOME/.t3/projects/t4/.local/t3code}"
from="${1:-1000}"; count="${2:-4000}"
out=.local/oracle; mkdir -p $out
cargo test -q -p t3-state -j 6 --test shell --no-run
parts=""
for i in 0 1 2 3 4; do
  (nice "$node" tools/oracle/main.ts "$t3" random $out/s$i.gz $((from + i * count)) "$count" </dev/null &&
    T4_ORACLE=$PWD/$out/s$i.gz nice cargo test -q -p t3-state --test shell -- --nocapture > $out/o$i.txt 2>&1) &
  parts="$parts $!"
done
failed=0
for part in $parts; do wait "$part" || failed=1; done
grep -h "casos, " $out/o*.txt || cat $out/o0.txt
[ $failed = 0 ] || { grep -h -A30 "casos distintos" $out/o*.txt | head -60; exit 1; }
