#!/usr/bin/env bash
# Quality table over a corpus, dot vs oxidot: x = all edge intersections,
# pairs = crossing pairs of edges sharing no node, hits = edges through nodes.
# Usage (inside `nix develop`): scripts/check.sh OUTDIR file.gv...
set -euo pipefail
out=$1
shift
mkdir -p "$out"
bin=${OXIDOT:-target/release/oxidot}
here=$(dirname "$0")
printf "%-24s %8s %8s %8s %8s %8s %8s\n" graph x-dot x-fast pairs-d pairs-f hits-d hits-f
for f in "$@"; do
  n=$(basename "$f" .gv)
  [ -f "$out/$n.dot.svg" ] || dot -Tsvg "$f" -o "$out/$n.dot.svg" 2>/dev/null
  "$bin" -q -Tsvg "$f" -o "$out/$n.fast.svg"
  read -r _ cd_ pd <<<"$(python3 "$here/crossings.py" "$out/$n.dot.svg")"
  read -r _ cf pf <<<"$(python3 "$here/crossings.py" "$out/$n.fast.svg")"
  hd=$(python3 "$here/overlaps.py" "$out/$n.dot.svg" | awk '{print $2}')
  hf=$(python3 "$here/overlaps.py" "$out/$n.fast.svg" | awk '{print $2}')
  printf "%-24s %8s %8s %8s %8s %8s %8s\n" "$n" "$cd_" "$cf" "$pd" "$pf" "$hd" "$hf"
done > "$out/rows.txt"
cat "$out/rows.txt"
awk '{a+=$2; b+=$3; c+=$4; d+=$5; e+=$6; f+=$7} END {printf "%-24s %8d %8d %8d %8d %8d %8d\n", "TOTAL", a, b, c, d, e, f}' "$out/rows.txt"
