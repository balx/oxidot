# oxidot

**Graphviz `dot` as one small, dependency-free Rust binary and crate.**

Graphviz is a C codebase with a stack of native libraries (cairo, pango,
expat, gd, ...): painful to install in CI images, impossible to embed in a
browser, and slow on big graphs. oxidot reimplements the `dot` engine in
safe Rust with **zero dependencies** (not even dev-dependencies): its own DOT
parser, layered layout, embedded font metrics and SVG writer.

```sh
oxidot -Tsvg graph.gv -o graph.svg      # drop-in for the common dot invocation
```

## Fast

`hyperfine -N`, Apple M5 Pro, macOS 27, dot 15.1.1 from nixpkgs (`-Tsvg` for both).
The synthetic graphs come from `scripts/gen_graph.py` (layered DAGs shaped
like dependency graphs, with a few clusters).

| Graph | Nodes / edges | dot | oxidot | Speedup |
|---|---:|---:|---:|---:|
| small (`tests/graphs/basic.gv`) | 5 / 4 | 121.7 ms | 8.9 ms | 13.6x |
| gallery `unix.gv` | 41 / 49 | 93.8 ms | 11.3 ms | 8.3x |
| medium | 500 / 750 | 198.4 ms | 39.1 ms | 5.1x |
| large | 5 000 / 7 500 | 7.60 s | 0.229 s | 33x |
| x-large | 10 000 / 15 000 | 66 s | 0.87 s | 76x |

Each row is one `hyperfine` run of both tools back to back on a laptop that
was busy with other work, so absolute times are noisy; the ratios are the
useful part.

Where the gain is smallest: mid-sized graphs (a few hundred nodes) run dot's
own algorithms end to end, network simplex for x coordinates and crossing
minimization from four starting orders (run on parallel threads), so the gain
there is about 5x. Above 2 500 layered nodes oxidot switches x coordinates
to Brandes-Köpf (linear time) and uses a single crossing-minimization start
with fewer passes, which is where dot's superlinear phases explode. Memory on
the x-large graph: 78 MB vs dot's 128 MB. Tiny graphs take about 7-9 ms end to
end here.

## Usage

```sh
oxidot -Tsvg in.gv -o out.svg        # file to file
cat in.gv | oxidot > out.svg         # stdin to stdout
oxidot -O a.gv b.gv                  # writes a.gv.svg, b.gv.svg
oxidot -Tjson in.gv                  # positions as JSON (points, y down)
oxidot -Tplain in.gv                 # Graphviz "plain" text format
oxidot -Grankdir=LR -Nshape=box in.gv
```

Accepted flags: `-T{svg,json,plain}`, `-o FILE`, `-O`, `-Kdot` (other engines
warn and fall back to dot), `-Gname=value`, `-Nname=value`, `-Ename=value`,
`-q` (no warnings), `-V`. Several input files and several graphs per file are
rendered in order. Malformed input fails with a position:

```text
$ printf 'digraph {\n  a -> ;\n}' | oxidot
Error: <stdin>:2:8: syntax error: expected an identifier, found ';'
```

Unknown shapes, colors or engines produce `Warning:` lines on stderr (like dot)
and rendering continues.

PNG, PDF and other raster/vector formats are out of scope for a zero-dependency
build: render the SVG with any SVG tool (`rsvg-convert`, a browser, resvg).

## Development

Everything runs inside the flake shell (`nix develop`): Rust, clippy, rustfmt,
hyperfine, the reference Graphviz, `rsvg-convert` and ImageMagick.

```sh
cargo test                                   # unit + end-to-end tests (std only)
cargo clippy --all-targets -- -D warnings
python3 scripts/gen_graph.py 5000 7500 > large.gv
OXIDOT_TIMING=1 oxidot large.gv -o /dev/null   # per-phase timings
```

## Clean room

oxidot is written from the published papers (Gansner, Koutsofios, North,
Vo: *A Technique for Drawing Directed Graphs*, 1993; Brandes and Köpf: *Fast
and Simple Horizontal Coordinate Assignment*, 2001), the public DOT language
and attribute documentation, and black-box comparison with `dot` output. No
Graphviz source code was read or ported. The color tables are generated from
the public color documentation page by `scripts/gen_colors.py`.

## License

MIT
