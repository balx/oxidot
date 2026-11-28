#!/usr/bin/env bash
# Side-by-side comparison sheets: reference dot (left) vs oxidot (right).
# Usage (inside `nix develop`): scripts/compare.sh OUTDIR file.gv...
# Writes OUTDIR/<name>.png per graph and OUTDIR/sheet.png with all of them.
set -euo pipefail
out=$1
shift
mkdir -p "$out"
bin=${OXIDOT:-target/release/oxidot}
pairs=()
for f in "$@"; do
  name=$(basename "$f" .gv)
  dot -Tsvg "$f" -o "$out/$name.dot.svg" 2>/dev/null || { echo "dot failed: $f"; continue; }
  "$bin" -q -Tsvg "$f" -o "$out/$name.fast.svg" || { echo "oxidot failed: $f"; continue; }
  for k in dot fast; do
    rsvg-convert -b white "$out/$name.$k.svg" -o "$out/$name.$k.png" 2>/dev/null
    # Keep sheets readable: cap the size of huge drawings.
    magick "$out/$name.$k.png" -resize '1400x1400>' "$out/$name.$k.png"
  done
  magick \( "$out/$name.dot.png" -background white -gravity north -splice 0x24 -pointsize 18 -annotate +0+2 "dot: $name" \) \
         \( "$out/$name.fast.png" -background white -gravity north -splice 0x24 -pointsize 18 -annotate +0+2 "oxidot: $name" \) \
         -background '#dddddd' -gravity north +smush 12 -bordercolor '#dddddd' -border 6 "$out/$name.png"
  pairs+=("$out/$name.png")
done
magick "${pairs[@]}" -background white -gravity west -append "$out/sheet.png"
echo "$out/sheet.png"
