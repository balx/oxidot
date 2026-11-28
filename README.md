# oxidot

[![CI](https://github.com/balx/oxidot/actions/workflows/ci.yml/badge.svg)](https://github.com/balx/oxidot/actions/workflows/ci.yml)

**Graphviz `dot` as one small, dependency-free Rust binary and crate.**
Same DOT language, same layered layout algorithm, SVG that looks like dot's,
in a binary of about 900 KB that also builds to WebAssembly. On a GitHub
runner it is 3-194x faster than dot, with fewer edge crossings overall.

```sh
oxidot -Tsvg graph.gv -o graph.svg      # drop-in for the common dot invocation
```

Graphviz is a C codebase with a stack of native libraries (cairo, pango,
expat, gd, ...): painful to install in CI images, impossible to embed in a
browser, and slow on big graphs. oxidot reimplements the `dot` engine in
safe Rust with **zero dependencies** (not even dev-dependencies): its own DOT
parser, network-simplex ranking, crossing minimization, coordinate
assignment, spline routing, HTML-like labels, record shapes, embedded font
metrics and SVG writer.

## Looks like dot

Left: Graphviz `dot` 15.1.1. Right: oxidot. Both rendered with `rsvg-convert`
from the [Graphviz gallery](https://graphviz.org/gallery/) sources.

![cluster](docs/compare-cluster.png)
![UML class diagram](docs/compare-UML_Class_diagram.png)
![Linux kernel diagram](docs/compare-Linux_kernel_diagram.png)
![unix](docs/compare-unix.png)
![records](docs/compare-datastruct.png)
![fsm](docs/compare-fsm.png)
![pprof](docs/compare-pprof.png)
![sdh](docs/compare-sdh.png)

The SVG has the same structure as dot's (`<g class="graph|cluster|node|edge">`,
`<title>`, comments, `xlink:href` anchors, the same coordinate system and number
formatting), so tools and CSS that post-process dot SVG keep working.

## Fast

Measured on a GitHub-hosted runner (`ubuntu-latest`, 4 cores, Linux) by the
[Benchmark workflow](https://github.com/balx/oxidot/actions/runs/46172984693),
`hyperfine -N`, SVG output, against dot from Graphviz 15.1.1 (from the repo's
Nix flake). Medium, large and x-large are synthetic layered graphs from
`scripts/gen_graph.py`.

| Graph | dot | oxidot | Speedup | Peak memory (dot / oxidot) |
|---|---:|---:|---:|---:|
| small (5 nodes) | 30.4 ms ± 0.3 | 1.3 ms ± 0.0 | 23.7x | 16.1 / 3.7 MiB |
| gallery `unix.gv` (41 nodes) | 32.8 ms ± 0.3 | 2.6 ms ± 0.0 | 12.8x | 16.4 / 4.0 MiB |
| medium (500 nodes, 750 edges) | 122.5 ms ± 0.5 | 36.1 ms ± 0.2 | 3.4x | 19.9 / 7.6 MiB |
| large (5,000 nodes, 7,500 edges) | 11.0 s ± 0.9 | 0.300 s ± 0.007 | 36.7x | 61.7 / 26.6 MiB |
| x-large (10,000 nodes, 15,000 edges), one run | 2.9 min | 0.9 s | 194x | 120.7 / 51.1 MiB |

Mid-sized graphs (a few hundred nodes) run dot's own algorithms end to end:
network simplex for x coordinates and crossing minimization from four starting
orders (run on parallel threads), so the gain there is smallest. Above 2 500
layered nodes oxidot switches x coordinates to Brandes-Köpf (linear time) and
uses a single crossing-minimization start with fewer passes, which is where
dot's superlinear phases explode.

## Layout quality: crossings and edges through nodes

Measured on the final SVG of both tools, the same way for both
(`scripts/check.sh`, which runs `scripts/crossings.py` and
`scripts/overlaps.py`), over the 23 directed examples of the Graphviz gallery,
by the same benchmark run:

| | dot | oxidot |
|---|---:|---:|
| Crossing edge pairs (edges sharing no node) | 608 | 528 |
| All curve intersections | 793 | 722 |
| Edges passing through a node | 2 | 0 |
| Graphs with fewer / same / more crossing pairs than dot | | 7 / 10 / 6 |

"All curve intersections" also counts edges that fan into the same node and
touch several times on the way in (ninja's 158 are almost all of that kind:
it has 10 real crossing pairs to dot's 12).

<details><summary>Per graph</summary>

| Graph | pairs dot | pairs oxidot | intersections dot | intersections oxidot | through nodes dot | through nodes oxidot |
|---|---:|---:|---:|---:|---:|---:|
| bazel | 0 | 0 | 2 | 1 | 0 | 0 |
| cluster | 1 | 1 | 1 | 1 | 0 | 0 |
| crazy | 2 | 3 | 4 | 5 | 0 | 0 |
| datastruct | 0 | 3 | 0 | 6 | 0 | 0 |
| fsm | 0 | 1 | 0 | 1 | 0 | 0 |
| Genetic_Programming | 0 | 0 | 0 | 0 | 0 | 0 |
| git | 0 | 0 | 0 | 0 | 0 | 0 |
| go-package | 38 | 35 | 40 | 36 | 0 | 0 |
| hello | 0 | 0 | 0 | 0 | 0 | 0 |
| kennedyanc | 7 | 7 | 9 | 9 | 0 | 0 |
| Linux_kernel_diagram | 0 | 1 | 0 | 1 | 1 | 0 |
| lion_share | 6 | 4 | 6 | 4 | 0 | 0 |
| neural-network | 0 | 0 | 0 | 0 | 0 | 0 |
| ninja | 12 | 10 | 154 | 158 | 0 | 0 |
| pprof | 1 | 2 | 1 | 2 | 0 | 0 |
| profile | 50 | 41 | 69 | 52 | 0 | 0 |
| psg | 1 | 1 | 1 | 1 | 0 | 0 |
| sdh | 30 | 25 | 31 | 25 | 0 | 0 |
| siblings | 389 | 329 | 401 | 351 | 0 | 0 |
| switch | 20 | 20 | 20 | 20 | 0 | 0 |
| UML_Class_diagram | 0 | 0 | 1 | 2 | 1 | 0 |
| unix | 2 | 3 | 2 | 4 | 0 | 0 |
| world | 49 | 42 | 51 | 43 | 0 | 0 |

</details>

## Install

Prebuilt binaries for macOS, Linux and Windows are on the [releases page](https://github.com/balx/oxidot/releases/latest).

```sh
# macOS and Linux
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/balx/oxidot/releases/latest/download/oxidot-installer.sh | sh

# Windows (PowerShell)
powershell -ExecutionPolicy Bypass -c "irm https://github.com/balx/oxidot/releases/latest/download/oxidot-installer.ps1 | iex"

# from source
cargo install --git https://github.com/balx/oxidot
```

The repo has a Nix flake with everything used for development, including the
reference Graphviz for comparisons: `nix develop`.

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

## Library

```toml
[dependencies]
oxidot = { git = "https://github.com/balx/oxidot" }
```

```rust
// From DOT source to SVG.
let svg = oxidot::render_svg("digraph { a -> b [label=hi] }")?;

// Or build a graph in code and read back the geometry.
let mut g = oxidot::Graph::new();                 // a digraph
g.set_graph_attr("rankdir", "LR");
let a = g.add_node("a");
let b = g.add_node("b");
for n in [a, b] {
    // Fixed node sizes in inches, e.g. measured by your own renderer.
    g.set_node_attr(n, "shape", "box");
    g.set_node_attr(n, "width", "1.5");
    g.set_node_attr(n, "height", "0.6");
    g.set_node_attr(n, "fixedsize", "true");
    g.set_node_attr(n, "label", "");
}
let e = g.add_edge(a, b);
g.set_edge_attr(e, "label", "uses");
let c = g.add_subgraph("cluster_pkg", None);         // clusters are named cluster*
g.add_to_subgraph(c, b);
g.set_subgraph_attr(c, "label", "package");

let lay = oxidot::layout(&g);
// All coordinates are points (1/72 in), origin top-left, y down.
let n = &lay.nodes[a];          // center n.pos, size n.width x n.height
let el = &lay.edges[e];         // el.points: cubic Bezier, 1 + 3k control points
let arrow = el.head_arrow;      // Some(Arrow { base, tip }) when the edge has a head
let label = &el.label;          // Some(LabelLayout { pos (center), width, height, .. })
let cl = &lay.clusters[0];      // cl.rect, cl.label
# Ok::<(), oxidot::ParseError>(())
```

The main types: `Graph` (nodes, edges, nested subgraphs, string attributes
exactly as in DOT), `Layout { width, height, nodes, edges, clusters, label,
warnings }`, `NodeLayout`, `EdgeLayout`, `ClusterLayout`. Rank constraints are
ordinary subgraphs with `rank=same|min|max|source|sink`; edges take `minlen`,
`weight`, `constraint`, ports (`tailport`, `headport`). `oxidot::text::Font`
exposes the built-in text measurement, and `oxidot::svg::render` turns a
`Layout` into SVG.

### WebAssembly

```sh
cargo rustc --release --lib --crate-type cdylib --target wasm32-unknown-unknown   # oxidot.wasm, ~690 KB
node scripts/wasm-smoke.mjs target/wasm32-unknown-unknown/release/oxidot.wasm
```

The module exports a tiny C ABI (`oxidot_alloc`, `oxidot_render`,
`oxidot_free`, see `src/wasm.rs`), so it runs in browsers and edge runtimes
without wasm-bindgen.

## What is supported

| Area | Status |
|---|---|
| DOT language | `graph`/`digraph`/`strict`, subgraphs, clusters, attribute statements, edge chains, `{a b} -> c`, ports with compass points, quoted/HTML strings, `+` concatenation, escapes, `//` `/* */` `#` comments, multiple graphs per file |
| Ranking | network simplex, cycle breaking, `rank=same/min/max/source/sink`, `minlen`, `weight`, `constraint=false`, `group`, compact cluster ranking (and `newrank=true`), rank balancing |
| Ordering | weighted median + transposition from four initial orders (depth/breadth-first, from sources/sinks, run in parallel threads), clusters kept contiguous and consistently ordered, flat edges, `ordering=out`, record/HTML port order |
| Coordinates | network simplex on dot's auxiliary graph (Brandes-Köpf for large graphs), cluster margins, `nodesep`, `ranksep`, `rankdir=TB/LR/BT/RL` |
| Edges | splines routed through rank corridors (funnel algorithm + Bezier fitting), `splines=line/polyline/false/none` (`ortho` is drawn as polyline), self loops, flat edges, parallel multi-edges, ports, `headclip/tailclip`, `compound` + `lhead/ltail`, `dir`, `arrowhead/arrowtail` (normal, inv, dot, odot, box, diamond, tee, vee, crow, empty, `o`/`l`/`r` modifiers, combinations), `arrowsize`, color lists (parallel strands) |
| Labels | node/edge/graph/cluster labels, `\n \l \r \N \G \E \T \H`, `xlabel`, `headlabel/taillabel` (`labelangle`, `labeldistance`), `labelloc`, `labeljust`, `fontname/fontsize/fontcolor` |
| Shapes | box, rect, square, ellipse, oval, circle, doublecircle, point, egg, triangle, invtriangle, diamond, trapezium, parallelogram, house, invhouse, pentagon, hexagon, septagon, octagon, doubleoctagon, tripleoctagon, polygon (`sides`, `skew`, `distortion`, `orientation`, `regular`, `peripheries`), Mdiamond, Msquare, Mcircle, plaintext, plain, none, underline, cylinder, note, tab, folder, box3d, component, star, record, Mrecord |
| HTML labels | text with `<b> <i> <u> <o> <s> <sub> <sup> <font> <br/>`, entities, `<table>` with `border`, `cellborder`, `cellspacing`, `cellpadding`, `bgcolor`, `color`, `colspan`, `rowspan`, `align`, `valign`, `balign`, `width/height/fixedsize`, `sides`, `port`, `<hr/>`, `<vr/>`, nested tables, rounded tables, HTML inside record fields |
| Styles | filled, dashed, dotted, bold, rounded, diagonals, invis, `setlinewidth`, `penwidth`, two-color linear and radial gradients, `peripheries` |
| Colors | X11, SVG and Brewer schemes (`colorscheme`, `/blues9/3`), `#rgb[a]`, HSV, transparency |
| Graph | `size` (with `!`), `bgcolor`, `pad`, `label`, `URL`/`href`/`tooltip`/`target` on nodes, edges and clusters |
| Output | SVG, JSON (oxidot's own schema, points, y down), plain |

Text is measured with embedded advance-width tables for Times, Helvetica and
Courier (regular/bold/italic), generated from the metric-compatible Liberation
fonts by `scripts/gen_font_metrics.py`. Other font names fall back to the
closest of the three families.

## Not supported yet

- Other engines: neato, fdp, sfdp, circo, twopi, osage, patchwork (`-K` warns and uses dot).
- Output formats other than SVG/JSON/plain: PNG, PDF, PS, xdot, canon, Graphviz's own `-Tjson` schema.
- `splines=ortho` and `curved` (approximated), `concentrate`, `ratio`, `page`, `rotate`/`landscape`, `nslimit`/`mclimit`/`searchsize`, `samehead`/`sametail`, `decorate`, `labelfloat`, `<img>` in HTML labels, `image` on nodes, wedged/striped fills, clusters' `peripheries`.
- Kerning and real font metrics for arbitrary fonts (no font library by design).
- Exact pixel parity: positions follow dot's algorithms but not its every tie-break, so orders and coordinates can differ, and some graphs get a few more crossings than dot (see the table above). Rotated and distorted polygons are close but not identical in size.
- If a file holds several graphs and a later one has a syntax error, nothing is written.

## Development

Everything runs inside the flake shell (`nix develop`): Rust, clippy, rustfmt,
hyperfine, the reference Graphviz, `rsvg-convert` and ImageMagick.

```sh
cargo test                                   # unit + end-to-end tests (std only)
cargo clippy --all-targets -- -D warnings
scripts/compare.sh /tmp/cmp tests/graphs/*.gv   # side-by-side PNGs vs dot, plus sheet.png
scripts/bench.sh                             # gallery quality + hyperfine vs dot (downloads the gallery)
scripts/check.sh /tmp/cmp ~/.cache/oxidot/gallery/*.gv   # crossings + edges through nodes, dot vs oxidot
python3 scripts/crossings.py out.svg         # crossings of one dot or oxidot SVG
python3 scripts/overlaps.py -v out.svg       # edges passing through nodes
python3 scripts/gen_graph.py 5000 7500 > large.gv
OXIDOT_TIMING=1 oxidot large.gv -o /dev/null   # per-phase timings
OXIDOT_DUMP=/tmp/dump my-embedding-app          # every graph given to layout() saved as DOT
```

`Graph::to_dot()` writes any graph (also one built through the API) back as DOT,
which is how the `tests/graphs/plantuml-*.gv` regressions were captured.

### Clean room

oxidot is written from the published papers (Gansner, Koutsofios, North,
Vo: *A Technique for Drawing Directed Graphs*, 1993; Brandes and Köpf: *Fast
and Simple Horizontal Coordinate Assignment*, 2001), the public DOT language
and attribute documentation, and black-box comparison with `dot` output. No
Graphviz source code was read or ported. The color tables are generated from
the public color documentation page by `scripts/gen_colors.py`.

## License

MIT
