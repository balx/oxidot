#!/usr/bin/env bash
# Compares oxidot with Graphviz dot: layout quality on the Graphviz gallery
# (scripts/check.sh), then speed with hyperfine on synthetic and real graphs.
# Run inside the Nix dev shell: nix develop -c scripts/bench.sh
# Writes markdown tables to $OUT/summary.md (and prints its path).
set -euo pipefail
CACHE=${CACHE:-$HOME/.cache/oxidot}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT=${OUT:-$CACHE/bench-results}
GALLERY=$CACHE/gallery
BIN=$ROOT/target/release/oxidot
mkdir -p "$OUT" "$GALLERY"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The directed examples of https://graphviz.org/gallery/ (sources as .gv.txt).
NAMES="bazel cluster crazy datastruct fsm Genetic_Programming git go-package hello
kennedyanc Linux_kernel_diagram lion_share neural-network ninja pprof profile psg
sdh siblings switch UML_Class_diagram unix world"
for n in $NAMES; do
  f=$GALLERY/$n.gv
  [ -s "$f" ] && continue
  curl -fsSL --retry 5 --retry-all-errors --connect-timeout 20 \
    -o "$work/$n.gv" "https://graphviz.org/Gallery/directed/$n.gv.txt"
  # A proxy or error page must not end up in the corpus.
  grep -qiE '^[[:space:]]*(strict[[:space:]]+)?(di)?graph([[:space:]]|\{|$)' "$work/$n.gv" ||
    { echo "not a DOT file: $n" >&2; exit 1; }
  mv "$work/$n.gv" "$f"
done

cargo build --release --quiet --manifest-path "$ROOT/Cargo.toml"
dot -V
"$BIN" --version

sum=$OUT/summary.md
{
  echo "## Layout quality (Graphviz gallery, $(echo $NAMES | wc -w | tr -d ' ') directed graphs)"
  echo
  echo "Measured on the SVG of both tools by scripts/crossings.py and scripts/overlaps.py."
  echo
} > "$sum"
files=()
for n in $NAMES; do files+=("$GALLERY/$n.gv"); done
OXIDOT=$BIN "$ROOT/scripts/check.sh" "$work/cmp" "${files[@]}" > "$work/total.txt" 2> "$work/rows.txt"
cat "$work/rows.txt" "$work/total.txt" # keep the per-graph rows in the log too
# Columns: graph, intersections dot/oxidot, crossing pairs dot/oxidot, edges through nodes dot/oxidot.
{
  echo "| Graph | pairs dot | pairs oxidot | intersections dot | intersections oxidot | through nodes dot | through nodes oxidot |"
  echo "|---|---:|---:|---:|---:|---:|---:|"
  cat "$work/rows.txt" "$work/total.txt" |
    awk 'NF == 7 && $1 != "graph" {printf "| %s | %s | %s | %s | %s | %s | %s |\n", $1, $4, $5, $2, $3, $6, $7}'
  echo
} >> "$sum"
cat "$work/total.txt"

python3 "$ROOT/scripts/gen_graph.py" 500 750 > "$work/medium.gv"
python3 "$ROOT/scripts/gen_graph.py" 5000 7500 > "$work/large.gv"
python3 "$ROOT/scripts/gen_graph.py" 10000 15000 > "$work/x-large.gv"
echo "## Speed (\`hyperfine -N\`, \`-Tsvg\`, $(dot -V 2>&1))" >> "$sum"
# name | file | hyperfine options (dot needs minutes on the largest graph)
while IFS='|' read -r name file opts; do
  echo "== $name"
  # shellcheck disable=SC2086
  hyperfine -N $opts --export-markdown "$work/t.md" \
    -n "dot" "dot -Tsvg $file -o $work/d.svg" \
    -n "oxidot" "$BIN -Tsvg $file -o $work/o.svg" < /dev/null
  { echo; echo "### $name"; echo; cat "$work/t.md"; } >> "$sum"
done <<EOF
small (tests/graphs/basic.gv, 5 nodes)|$ROOT/tests/graphs/basic.gv|--warmup 3 --runs 20
gallery unix.gv (41 nodes)|$GALLERY/unix.gv|--warmup 3 --runs 20
medium (500 nodes, 750 edges)|$work/medium.gv|--warmup 1 --runs 10
large (5000 nodes, 7500 edges)|$work/large.gv|--runs 3
x-large (10000 nodes, 15000 edges)|$work/x-large.gv|--runs 1
EOF
echo "$sum"
